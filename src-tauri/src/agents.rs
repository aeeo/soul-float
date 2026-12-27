//! Agents 模式：把 claude / codex 的 hook 事件收成一份本地状态文件。
//!
//! 数据流只有一件事：hook 脚本把原始事件落到磁盘 → 本模块按时间顺序重放 → `agents.json`。
//! 没有常驻守护进程，也不监听任何端口：hook 只管落盘，读侧只读文件。
//!
//! 三条硬约束：
//! - 落盘一律「临时文件 + rename」，别人不会读到写了一半的文件；
//! - hook 脚本怎么坏都不许阻塞 agent：出错就 `exit 0`，什么都不做；
//! - 拿不准就写 `unknown`。任何路径都不许把未知状态显示成 `done`。

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `agents.json` 的结构版本。
pub const SCHEMA_VERSION: u32 = 1;
/// 支持的两个 hook 来源。
pub const SOURCES: [&str; 2] = ["claude", "codex"];
/// DSH 会话来源：只读它的会话缓存，不装 hook、也不进 SOURCES。
pub const DSH_SOURCE: &str = "dsh";
/// 六种状态。状态只影响展示样式，排序交给各来源自己的时间顺序。
pub const STATES: [&str; 6] = ["waiting", "working", "blocked", "done", "idle", "unknown"];

/// 侧栏「Agent」段支持的应用目录。
///
/// 有会话源的来源见 `session` 字段：Claude / Codex 走 hook，DSH / WorkBuddy /
/// WorkBuddy AI / Qoder 只读本地会话库；其余只管理独立桌面窗口。
/// Windows 用 exe 名 + 安装路径片段识别进程，macOS 用应用名识别；
/// 两边共用同一个 id / 名称顺序，新增应用只改这一张表。
#[derive(Clone, Copy, Debug)]
pub struct AgentApp {
    pub id: &'static str,
    pub name: &'static str,
    /// 有会话来源；false 表示只管理独立窗口。
    pub session: bool,
    /// Windows 可执行文件名（小写，含 .exe）。
    pub exe: &'static [&'static str],
    /// Windows 安装路径里必须出现的片段（小写）。
    pub path_hints: &'static [&'static str],
    /// macOS 应用名（NSWorkspace / CGWindow owner）。
    pub mac_names: &'static [&'static str],
}

pub const AGENT_APPS: &[AgentApp] = &[
    AgentApp {
        id: "codex",
        name: "Codex",
        session: true,
        exe: &["chatgpt.exe", "codex.exe"],
        path_hints: &["openai.codex_", "\\codex\\"],
        mac_names: &["Codex"],
    },
    AgentApp {
        id: "claude",
        name: "Claude Code",
        session: true,
        exe: &["claude.exe"],
        path_hints: &["\\claude\\", "claude_", "anthropic.claude_"],
        mac_names: &["Claude"],
    },
    AgentApp {
        id: "dsh",
        name: "DSH",
        session: true,
        exe: &["deepseek harness.exe"],
        path_hints: &["\\deepseek harness\\"],
        mac_names: &["DeepSeek Harness"],
    },
    AgentApp {
        id: "workbuddy",
        name: "WorkBuddy",
        session: true,
        exe: &["workbuddy.exe", "workbuddy-app.exe"],
        path_hints: &["\\workbuddy\\"],
        mac_names: &["WorkBuddy"],
    },
    AgentApp {
        id: "workbuddy-ai",
        name: "WorkBuddy AI",
        session: true,
        exe: &["workbuddyai.exe", "workbuddyai-app.exe"],
        path_hints: &["\\workbuddyai\\"],
        mac_names: &["WorkBuddy AI", "WorkBuddyAI"],
    },
    AgentApp {
        id: "qoder",
        name: "Qoder",
        session: true,
        exe: &["qoder.exe", "qoder cn.exe", "qoder ide.exe"],
        path_hints: &["\\qoder\\", "\\qoder cn\\"],
        mac_names: &["Qoder", "Qoder CN"],
    },
    AgentApp {
        id: "trae",
        name: "Trae",
        session: false,
        exe: &["trae.exe", "trae cn.exe"],
        path_hints: &["\\trae\\", "\\trae cn\\"],
        mac_names: &["Trae", "Trae CN"],
    },
    AgentApp {
        id: "opencode",
        name: "OpenCode",
        session: false,
        exe: &["opencode.exe"],
        path_hints: &["\\opencode\\", "ai.opencode.desktop"],
        mac_names: &["OpenCode"],
    },
    AgentApp {
        id: "deepai",
        name: "DeepAI Code",
        session: false,
        exe: &["deepai code.exe"],
        path_hints: &["\\deepai-code-desktop\\", "\\deepai code\\"],
        mac_names: &["DeepAI Code"],
    },
    AgentApp {
        id: "doubao",
        name: "豆包",
        session: false,
        exe: &["doubao.exe", "doubaoapp.exe"],
        path_hints: &["\\doubao\\", "\\豆包\\"],
        mac_names: &["Doubao", "豆包"],
    },
    AgentApp {
        id: "qianwen",
        name: "千问",
        session: false,
        exe: &["qianwen.exe", "qwen.exe"],
        path_hints: &["\\qianwen\\", "\\qwen\\", "\\tongyi", "\\千问\\"],
        mac_names: &["Qianwen", "千问", "Qwen"],
    },
    AgentApp {
        id: "kimi",
        name: "Kimi",
        session: false,
        exe: &["kimi.exe"],
        path_hints: &["\\kimi\\"],
        mac_names: &["Kimi"],
    },
    AgentApp {
        id: "windsurf",
        name: "Windsurf",
        session: false,
        exe: &["windsurf.exe"],
        path_hints: &["\\windsurf\\"],
        mac_names: &["Windsurf"],
    },
];

pub fn agent_app(id: &str) -> Option<&'static AgentApp> {
    AGENT_APPS.iter().find(|a| a.id == id)
}

pub fn is_known_source(id: &str) -> bool {
    agent_app(id).is_some()
}

/// 不走 hook、直接读本机会话库的来源。
pub const LOCAL_SESSION_SOURCES: [&str; 4] = [DSH_SOURCE, "workbuddy", "workbuddy-ai", "qoder"];

pub fn is_local_session_source(id: &str) -> bool {
    LOCAL_SESSION_SOURCES.contains(&id)
}

/// 给前端渲染来源列表用的静态元数据（顺序即侧栏顺序）。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAppMeta {
    pub id: String,
    pub name: String,
    pub session: bool,
    pub local_sessions: bool,
}

pub fn catalog_meta() -> Vec<AgentAppMeta> {
    AGENT_APPS
        .iter()
        .map(|a| AgentAppMeta {
            id: a.id.to_string(),
            name: a.name.to_string(),
            session: a.session,
            local_sessions: is_local_session_source(a.id),
        })
        .collect()
}
/// working 多久没有新事件就降级成 unknown（只降不升，绝不冒充 done）。
pub const WORKING_TIMEOUT_MS: u64 = 30 * 60 * 1000;
/// 单个事件文件最多读这么多：hook 可能把整段工具输出也塞进来。
pub const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;
/// 坏事件文件最多留几份，够排查又不至于无限长。
const BAD_KEEP: usize = 20;
/// 配置备份最多留几份（与 config.rs 同一套规矩）。
const BACKUP_MAX: usize = 10;

// ---------------------------------------------------------------------------
// 路径
// ---------------------------------------------------------------------------

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn home_dir() -> Option<PathBuf> {
    let keys: &[&str] = if cfg!(windows) {
        &["USERPROFILE", "HOME"]
    } else {
        &["HOME"]
    };
    keys.iter()
        .find_map(|k| non_empty_env(k))
        .map(PathBuf::from)
}

/// Agents 状态的根目录，默认 `%LOCALAPPDATA%\SoulFloat`。
pub fn state_dir() -> PathBuf {
    if let Some(p) = non_empty_env("SOULFLOAT_STATE_DIR") {
        return PathBuf::from(p);
    }
    if cfg!(windows) {
        if let Some(base) = non_empty_env("LOCALAPPDATA") {
            return PathBuf::from(base).join("SoulFloat");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = home_dir() {
            return home.join("Library/Application Support/SoulFloat");
        }
    } else {
        if let Some(x) = non_empty_env("XDG_STATE_HOME") {
            return PathBuf::from(x).join("SoulFloat");
        }
        if let Some(home) = home_dir() {
            return home.join(".local/state/SoulFloat");
        }
    }
    PathBuf::from(".").join("SoulFloat")
}

pub fn agents_path() -> PathBuf {
    state_dir().join("agents.json")
}

pub fn events_dir() -> PathBuf {
    state_dir().join("agents").join("events")
}

fn events_root(state: &Path) -> PathBuf {
    state.join("agents").join("events")
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn mtime_ms(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

fn agent_name(source: &str) -> &'static str {
    agent_app(source).map(|a| a.name).unwrap_or("Agent")
}

/// 每个来源要装的 hook 事件。刻意只装「回合边界 + 待批准」这几个：
/// 每装一个逐次触发的 hook（PreToolUse 之类），就是给 agent 的每一次工具调用加一次进程启动。
const CLAUDE_EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "Stop",
    "Interrupt",
    "StopFailure",
    "SessionEnd",
];
const CODEX_EVENTS: [&str; 5] = [
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "Stop",
    "Interrupt",
];

fn events_for(source: &str) -> Result<&'static [&'static str], String> {
    match source {
        "claude" => Ok(&CLAUDE_EVENTS),
        "codex" => Ok(&CODEX_EVENTS),
        other => Err(format!("未知来源：{other}")),
    }
}

// ---------------------------------------------------------------------------
// 状态文件
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSession {
    /// `source:session_id`
    pub id: String,
    /// 来源：claude / codex
    pub source: String,
    /// 显示名：Claude / Codex
    pub agent: String,
    pub session_id: String,
    pub title: String,
    pub cwd: String,
    /// waiting / working / blocked / done / idle / unknown
    pub state: String,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// 从宿主本地历史库读到的旧会话：只读展示，没有实时回合状态。
    #[serde(default, skip_serializing_if = "is_false")]
    pub history: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn default_schema() -> u32 {
    SCHEMA_VERSION
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsFile {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub sessions: Vec<AgentSession>,
}

impl Default for AgentsFile {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            updated_at: 0,
            sessions: Vec::new(),
        }
    }
}

/// 会话顺序只跟来源自己的顺序走：最近活跃的在最上面。
///
/// 以前先按状态分组再按时间排，状态每变一次（working → done → idle）
/// 列表里的行就跳一次；面板还得再「等待确认置顶」跳第二次。
/// 现在状态只影响行样式，不再改变顺序。
fn sort_sessions(sessions: &mut [AgentSession]) {
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
}

/// 每个来源只保留最近的 `limit` 条；调用前先排序，顺序即保留顺序。
fn cap_per_source(sessions: &mut Vec<AgentSession>, limit: usize) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    sessions.retain(|session| {
        let count = counts.entry(session.source.clone()).or_insert(0);
        if *count >= limit {
            false
        } else {
            *count += 1;
            true
        }
    });
}

fn finalize_sessions(mut sessions: Vec<AgentSession>) -> Vec<AgentSession> {
    sort_sessions(&mut sessions);
    cap_per_source(&mut sessions, SESSION_LIMIT);
    sessions
}

/// 跨来源待办数的是全部 waiting 会话，不受每来源 50 条的展示上限影响。
fn waiting_sessions(sessions: &[AgentSession]) -> Vec<AgentSession> {
    let mut out: Vec<AgentSession> = sessions
        .iter()
        .filter(|session| session.state == "waiting")
        .cloned()
        .collect();
    sort_sessions(&mut out);
    out
}

fn read_agents(path: &Path) -> AgentsFile {
    let Ok(text) = fs::read_to_string(path) else {
        return AgentsFile::default();
    };
    match serde_json::from_str::<AgentsFile>(&text) {
        Ok(mut f) => {
            f.schema_version = SCHEMA_VERSION;
            f
        }
        Err(e) => {
            // 状态文件是派生数据，坏了就重建；但不要把坏文件当空文件直接覆盖掉，
            // 至少让人在日志里看见一次。
            eprintln!("[soul-float] agents.json 解析失败，按空状态重建：{e}");
            AgentsFile::default()
        }
    }
}

/// 原子写：临时文件 → rename。Windows 的 rename 会替换已存在的目标。
fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir).map_err(|e| format!("创建目录失败：{e}"))?;
        }
    }
    let tmp = path.with_extension("json.tmp");
    let _ = fs::remove_file(&tmp);
    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&tmp)
            .map_err(|e| format!("写临时文件失败：{e}"))?;
        f.write_all(text.as_bytes())
            .map_err(|e| format!("写入失败：{e}"))?;
        f.flush().map_err(|e| format!("落盘失败：{e}"))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("替换失败：{e}"))
}

/// 事件文件只给自己读：Unix 上显式 0600，Windows 跟着用户目录 ACL。
fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    use std::io::Write as _;
    let mut f = opts.open(path)?;
    f.write_all(body)?;
    f.flush()
}

fn write_agents(path: &Path, file: &AgentsFile) -> Result<bool, String> {
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(file).map_err(|e| format!("序列化失败：{e}"))?
    );
    if let Ok(old) = fs::read_to_string(path) {
        if old == text {
            return Ok(false);
        }
    }
    atomic_write(path, &text)?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// 事件读取与状态机
// ---------------------------------------------------------------------------

/// 事件文件名：`<13 位毫秒>-<来源>-<事件名>-<随机串>.evt`。
/// 时间放最前面，文件名排序就是时间顺序，不用信文件 mtime。
fn parse_stem(stem: &str) -> Option<(u64, &str, &str)> {
    let mut it = stem.split('-');
    let ms = it.next()?;
    if ms.len() != 13 {
        return None;
    }
    let at: u64 = ms.parse().ok()?;
    let source = it.next()?;
    let name = it.next()?;
    if !SOURCES.contains(&source) || name.is_empty() {
        return None;
    }
    Some((at, source, name))
}

fn read_event(path: &Path) -> Result<(String, String, u64, Value), String> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "事件文件名不是 UTF-8".to_string())?;
    let (at, source, name) =
        parse_stem(stem).ok_or_else(|| format!("事件文件名格式不对：{stem}"))?;
    let f = fs::File::open(path).map_err(|e| format!("打开事件失败：{e}"))?;
    let mut buf = Vec::new();
    f.take(MAX_EVENT_BYTES)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读事件失败：{e}"))?;
    let text = String::from_utf8_lossy(&buf);
    let payload = if text.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).map_err(|e| format!("事件不是 JSON：{e}"))?
    };
    Ok((source.to_string(), name.to_string(), at, payload))
}

/// 事件 → 状态。返回 None 表示「没见过的名字」：保持原状态，绝不猜成 done。
fn state_for(name: &str) -> Option<&'static str> {
    match name {
        "SessionStart" => Some("idle"),
        "UserPromptSubmit" => Some("working"),
        "PreToolUse" | "PostToolUse" | "PostToolBatch" => Some("working"),
        "PermissionRequest" => Some("waiting"),
        "Stop" => Some("done"),
        "Interrupt" | "StopFailure" => Some("blocked"),
        _ => None,
    }
}

fn is_keepalive(name: &str) -> bool {
    matches!(name, "PreToolUse" | "PostToolUse" | "PostToolBatch")
}

fn str_at(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        v.get(*k)
            .and_then(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    })
}

fn shorten(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= n {
        return flat;
    }
    let mut out: String = flat.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn session_key(source: &str, payload: &Value) -> (String, String) {
    let sid = str_at(
        payload,
        &[
            "session_id",
            "sessionId",
            "conversation_id",
            "conversationId",
            "thread_id",
        ],
    )
    .unwrap_or_else(|| "anonymous".to_string());
    (format!("{source}:{sid}"), sid)
}

fn detail_for(name: &str, payload: &Value) -> Option<String> {
    match name {
        "PermissionRequest" => Some(match str_at(payload, &["tool_name", "toolName", "tool"]) {
            Some(t) => format!("等待批准：{t}"),
            None => "等待批准".to_string(),
        }),
        "Interrupt" => Some("已中断".to_string()),
        "StopFailure" => Some(match str_at(payload, &["error", "message", "reason"]) {
            Some(m) => format!("出错：{}", shorten(&m, 60)),
            None => "出错".to_string(),
        }),
        _ => None,
    }
}

fn mapped_or_unknown(state: Option<&str>) -> String {
    state.unwrap_or("unknown").to_string()
}

/// 把一条事件应用到会话表上。返回 true 表示会话表变了。
fn apply_one(
    sessions: &mut Vec<AgentSession>,
    source: &str,
    name: &str,
    at: u64,
    payload: &Value,
) -> bool {
    let (id, sid) = session_key(source, payload);

    if name == "SessionEnd" {
        let before = sessions.len();
        sessions.retain(|s| s.id != id);
        return sessions.len() != before;
    }

    let mapped = state_for(name);
    let cwd = str_at(
        payload,
        &[
            "cwd",
            "working_directory",
            "workingDirectory",
            "project_path",
            "projectPath",
        ],
    );
    let prompt = if name == "UserPromptSubmit" {
        str_at(payload, &["prompt", "user_prompt", "message"])
    } else {
        None
    };
    let detail = detail_for(name, payload);

    if let Some(s) = sessions.iter_mut().find(|s| s.id == id) {
        // 待批准只能被「真的又动了」的事件清掉：keepalive 不覆盖 waiting。
        let skip_state = is_keepalive(name) && s.state == "waiting";
        let applied = match mapped {
            Some(state) if !skip_state => {
                s.state = state.to_string();
                matches!(state, "working" | "done")
            }
            Some(_) => false,
            None => {
                if s.state.is_empty() {
                    s.state = "unknown".to_string();
                    s.detail = Some(format!("未识别事件：{name}"));
                }
                false
            }
        };
        if s.cwd.is_empty() {
            if let Some(c) = &cwd {
                s.cwd = c.clone();
            }
        }
        // 标题只认第一句提示词，之后再改会让同一条任务在条上换名字。
        if let Some(p) = &prompt {
            let default_title = default_title(&s.cwd, source);
            if s.title.is_empty() || s.title == default_title {
                s.title = shorten(p, 80);
            }
        }
        if s.title.is_empty() {
            s.title = default_title(&s.cwd, source);
        }
        // 「在干活 / 干完了」会清掉上一轮的说明；keepalive 与待批准都留着。
        if detail.is_some() {
            s.detail = detail;
        } else if applied {
            s.detail = None;
        }
        s.updated_at = s.updated_at.max(at);
        return true;
    }

    let mut s = AgentSession {
        id,
        source: source.to_string(),
        agent: agent_name(source).to_string(),
        session_id: sid,
        title: String::new(),
        cwd: cwd.clone().unwrap_or_default(),
        state: mapped_or_unknown(mapped),
        updated_at: at,
        detail,
        history: false,
    };
    if s.session_id == "anonymous" {
        s.detail = Some(format!("事件缺少 session_id（{name}）"));
    }
    if let Some(p) = &prompt {
        s.title = shorten(p, 80);
    }
    if s.title.is_empty() {
        s.title = default_title(&s.cwd, source);
    }
    sessions.push(s);
    true
}

fn default_title(cwd: &str, source: &str) -> String {
    let last = Path::new(cwd)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty());
    match last {
        Some(name) => name.to_string(),
        None => agent_name(source).to_string(),
    }
}

fn apply_timeouts(sessions: &mut [AgentSession], now: u64) -> bool {
    let mut changed = false;
    for s in sessions.iter_mut() {
        if s.state == "working" && now.saturating_sub(s.updated_at) > WORKING_TIMEOUT_MS {
            s.state = "unknown".to_string();
            s.detail = Some("30 分钟没有新事件".to_string());
            changed = true;
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// 轮询
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollReport {
    pub agents_path: String,
    pub events_processed: usize,
    pub events_failed: usize,
    /// 这一轮没来得及处理的（正常情况下是 0，用于自检）。
    pub pending_events: usize,
    pub changed: bool,
    pub file: AgentsFile,
}

/// 清理上一轮崩溃留下的半成品。只认 60 秒之前的，别抢正在写的那份。
fn cleanup_stale(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let now = now_ms();
    for entry in rd.flatten() {
        let p = entry.path();
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext != "taken" && ext != "tmp" {
            continue;
        }
        let stale = mtime_ms(&p)
            .map(|m| now.saturating_sub(m) > 60_000)
            .unwrap_or(false);
        if stale {
            let _ = fs::remove_file(&p);
        }
    }
}

fn list_events(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("evt"))
        .collect();
    list.sort();
    list
}

fn park_bad(dir: &Path, path: &Path) {
    let bad = dir.join("bad");
    let _ = fs::create_dir_all(&bad);
    let name = path.file_name().map(|s| s.to_owned()).unwrap_or_default();
    let _ = fs::rename(path, bad.join(name));
    // 只留最近几份，排查看最新的就够
    if let Ok(rd) = fs::read_dir(&bad) {
        let mut list: Vec<(u64, PathBuf)> = rd
            .flatten()
            .map(|e| (mtime_ms(&e.path()).unwrap_or(0), e.path()))
            .collect();
        list.sort();
        for (_, p) in list.iter().take(list.len().saturating_sub(BAD_KEEP)) {
            let _ = fs::remove_file(p);
        }
    }
}

/// 跑一轮：认领事件 → 重放 → 落盘。
pub fn poll_in(state: &Path) -> Result<PollReport, String> {
    let events = events_root(state);
    let agents = state.join("agents.json");
    fs::create_dir_all(&events).map_err(|e| format!("创建事件目录失败：{e}"))?;
    cleanup_stale(&events);

    let mut file = read_agents(&agents);
    let mut processed = 0usize;
    let mut failed = 0usize;

    for path in list_events(&events) {
        // 认领：改名成 .taken。两个读侧同时跑时，只有一个能改成，另一个自然跳过。
        let taken = path.with_extension("taken");
        if fs::rename(&path, &taken).is_err() {
            continue;
        }
        match read_event(&taken) {
            Ok((source, name, at, payload)) if payload.is_object() => {
                apply_one(&mut file.sessions, &source, &name, at, &payload);
                processed += 1;
                let _ = fs::remove_file(&taken);
            }
            Ok((_, _, _, _)) => {
                let _ = fs::remove_file(&taken);
                failed += 1;
            }
            Err(e) => {
                eprintln!("[soul-float] 事件读不动，挪到 bad/：{e}");
                park_bad(&events, &taken);
                failed += 1;
            }
        }
    }

    let now = now_ms();
    let aged = apply_timeouts(&mut file.sessions, now);
    sort_sessions(&mut file.sessions);
    file.schema_version = SCHEMA_VERSION;
    if processed > 0 || failed > 0 || aged {
        file.updated_at = now;
    }
    let changed = write_agents(&agents, &file)?;

    Ok(PollReport {
        agents_path: agents.display().to_string(),
        events_processed: processed,
        events_failed: failed,
        pending_events: list_events(&events).len(),
        changed,
        file,
    })
}

pub fn poll() -> Result<PollReport, String> {
    poll_in(&state_dir())
}

/// 有没有待处理的事件（App 每秒拿来决定要不要干活）。
pub fn pending_events() -> usize {
    list_events(&events_dir()).len()
}

// ---------------------------------------------------------------------------
// 接收器：hook 直接跑 `soul-float --agents-event <来源> <事件>`，把 stdin 落成事件文件。
// 只有一个实现（不再生成 ps1 / sh 脚本）：少一份要维护、还要防编码和引号坑的代码。
// ---------------------------------------------------------------------------

fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("soul-float"))
}

/// 把一条 hook 事件原子地落到事件目录。调用方（CLI）拿到错误也只 exit 0：
/// hook 失败绝不能挡住 agent。
pub fn record_event(source: &str, name: &str, raw: &[u8]) -> Result<PathBuf, String> {
    record_event_in(&state_dir(), source, name, raw)
}

fn record_event_in(state: &Path, source: &str, name: &str, raw: &[u8]) -> Result<PathBuf, String> {
    if !SOURCES.contains(&source) {
        return Err(format!("未知来源：{source}"));
    }
    let name: String = name.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    let name = if name.is_empty() {
        "Unknown".to_string()
    } else {
        name
    };
    let dir = events_root(state);
    fs::create_dir_all(&dir).map_err(|e| format!("创建事件目录失败：{e}"))?;
    // 事件里有 prompt / 命令行，同机其他用户不该读得到（Windows 上由用户目录 ACL 兜底）
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let body: &[u8] = if raw.is_empty() { b"{}" } else { raw };
    // 同一毫秒里同名事件也要能分开：毫秒 + pid + 进程内序号 + 纳秒尾巴。
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..8 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let ms = now.as_millis();
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = dir.join(format!(
            "{ms:013}-{source}-{name}-{:x}{seq:02x}{:03x}.evt",
            std::process::id(),
            now.subsec_nanos() & 0xfff
        ));
        let tmp = path.with_extension("tmp");
        if write_private(&tmp, body).is_err() {
            continue;
        }
        if fs::rename(&tmp, &path).is_ok() {
            return Ok(path);
        }
        let _ = fs::remove_file(&tmp);
    }
    Err("事件文件写不进去".to_string())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// hook 命令。`--agents-event` 是识别「这条 hook 是我们的」的唯一标记：
/// 认命令而不是认路径，App 挪了位置也能正确卸载。
fn hook_command(exe: &Path, source: &str, event: &str) -> String {
    let exe = exe.display().to_string();
    if cfg!(windows) {
        format!("\"{exe}\" --agents-event {source} {event}")
    } else {
        format!("{} --agents-event {source} {event}", sh_quote(&exe))
    }
}

// ---------------------------------------------------------------------------
// 安装 / 卸载
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    pub source: String,
    pub config_path: String,
    pub events: Vec<String>,
    pub command: String,
    pub changed: bool,
    pub created: bool,
    /// 卸载时文件是我们建的就删掉了（宿主自己建的文件不会动）。
    pub deleted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
}

/// 安装记录：只记「我们做过什么」，用来把自己的痕迹收干净。
/// 文件在建它之前是否已存在决定卸载时能不能删；备份路径决定删哪些 .bak。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallState {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub sources: std::collections::BTreeMap<String, InstalledRecord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRecord {
    pub config: String,
    /// 这个文件是我们建的（安装前不存在）。
    #[serde(default)]
    pub created: bool,
    /// 我们生成过的备份，卸载时一并删掉。
    #[serde(default)]
    pub backups: Vec<String>,
}

fn install_state_path() -> PathBuf {
    state_dir().join("install.json")
}

fn load_install_state() -> InstallState {
    fs::read_to_string(install_state_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_install_state(state: &InstallState) -> Result<(), String> {
    let dir = state_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("建状态目录失败：{e}"))?;
    let text =
        serde_json::to_string_pretty(state).map_err(|e| format!("序列化安装记录失败：{e}"))?;
    atomic_write(&dir.join("install.json"), &format!("{text}\n"))
}

/// 用户主动清理过就留下这个标记：App 下次启动不再自动装回去。
fn disabled_marker() -> PathBuf {
    state_dir().join("agents.disabled")
}

pub fn disabled() -> bool {
    disabled_marker().exists()
}

/// 用户手动卸过（`--agents-uninstall`）就留下这个标记：App 启动不再自动补装，
/// 但不代表「彻底清理」——已采集的会话数据还在。
fn off_marker() -> PathBuf {
    state_dir().join("agents.off")
}

pub fn off() -> bool {
    off_marker().exists()
}

/// 顶层只剩空容器（`{"hooks":{}}` 之类）就算「里面没东西了」。
fn effectively_empty(root: &Value) -> bool {
    match root.as_object() {
        Some(obj) => obj.values().all(|v| match v {
            Value::Object(m) => m.is_empty(),
            Value::Array(a) => a.is_empty(),
            Value::Null => true,
            _ => false,
        }),
        None => false,
    }
}

/// 卸载之后：如果这个文件当初是我们建的、而且现在空了，就删掉。
fn drop_if_created_and_empty(config: &Path) -> bool {
    let Ok(text) = fs::read_to_string(config) else {
        return false;
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    effectively_empty(&root) && fs::remove_file(config).is_ok()
}

fn claude_home_dir() -> PathBuf {
    non_empty_env("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".claude")))
        .unwrap_or_else(|| PathBuf::from(".claude"))
}

fn claude_config_path() -> PathBuf {
    claude_home_dir().join("settings.json")
}

fn codex_home_dir() -> PathBuf {
    non_empty_env("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".codex")))
        .unwrap_or_else(|| PathBuf::from(".codex"))
}

fn codex_config_path() -> PathBuf {
    codex_home_dir().join("hooks.json")
}

fn config_path_for(source: &str) -> Result<PathBuf, String> {
    match source {
        "claude" => Ok(claude_config_path()),
        "codex" => Ok(codex_config_path()),
        other => Err(format!("未知来源：{other}")),
    }
}

fn is_our_hook(hook: &Value) -> bool {
    hook.get("command")
        .and_then(|c| c.as_str())
        .map(|c| c.contains("--agents-event"))
        .unwrap_or(false)
}

/// hook 命令里的可执行文件路径：Windows 用双引号，Unix 用单引号；都没有就取第一个词。
fn command_exe(command: &str) -> String {
    let s = command.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return rest[..end].to_string();
        }
    }
    if let Some(rest) = s.strip_prefix('\'') {
        if let Some(end) = rest.find('\'') {
            return rest[..end].to_string();
        }
    }
    s.split_whitespace().next().unwrap_or("").to_string()
}

fn hook_binary_missing(command: &str) -> bool {
    let got = command_exe(command);
    got.is_empty() || !Path::new(&got).exists()
}

fn our_commands(root: &Value, source: &str) -> Vec<String> {
    let Ok(events) = events_for(source) else {
        return Vec::new();
    };
    let Some(hooks) = root.get("hooks").and_then(|h| h.as_object()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for event in events {
        let Some(arr) = hooks.get(*event).and_then(|v| v.as_array()) else {
            continue;
        };
        for group in arr {
            let Some(inner) = group.get("hooks").and_then(|h| h.as_array()) else {
                continue;
            };
            for h in inner {
                if !is_our_hook(h) {
                    continue;
                }
                if let Some(c) = h.get("command").and_then(|c| c.as_str()) {
                    out.push(c.to_string());
                }
            }
        }
    }
    out
}

fn is_empty_group(group: &Value) -> bool {
    group
        .get("hooks")
        .and_then(|h| h.as_array())
        .map(|a| a.is_empty())
        .unwrap_or(true)
}

fn merge_hooks(root: &mut Value, source: &str) -> Result<(), String> {
    let events = events_for(source)?;
    let exe = exe_path();
    let obj = root
        .as_object_mut()
        .ok_or_else(|| format!("{source} 的 hook 配置顶层不是 JSON 对象，已停止，未写盘"))?;
    if !obj.contains_key("hooks") {
        obj.insert("hooks".to_string(), json!({}));
    }
    let hooks = obj
        .get_mut("hooks")
        .and_then(|h| h.as_object_mut())
        .ok_or_else(|| format!("{source} 配置里的 hooks 不是 JSON 对象，已停止，未写盘"))?;

    for event in events {
        if !hooks.contains_key(*event) {
            hooks.insert((*event).to_string(), json!([]));
        }
        let arr = hooks
            .get_mut(*event)
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| format!("{source} 配置里 hooks.{event} 不是数组，已停止，未写盘"))?;

        // 先清掉旧版本/旧路径留下的自己，再追加一份当前的：重复跑安装不会越装越多。
        for group in arr.iter_mut() {
            if let Some(inner) = group.get_mut("hooks").and_then(|h| h.as_array_mut()) {
                inner.retain(|h| !is_our_hook(h));
            }
        }
        arr.retain(|g| !is_empty_group(g));
        arr.push(json!({
            "hooks": [{
                "type": "command",
                "command": hook_command(&exe, source, event),
                "timeout": 10
            }]
        }));
    }
    Ok(())
}

fn remove_hooks(root: &mut Value, source: &str) -> Result<bool, String> {
    let events = events_for(source)?;
    let obj = root
        .as_object_mut()
        .ok_or_else(|| format!("{source} 的 hook 配置顶层不是 JSON 对象，已停止，未写盘"))?;
    let Some(hooks) = obj.get_mut("hooks").and_then(|h| h.as_object_mut()) else {
        return Ok(false);
    };
    let mut changed = false;
    for event in events {
        if let Some(arr) = hooks.get_mut(*event).and_then(|v| v.as_array_mut()) {
            for group in arr.iter_mut() {
                if let Some(inner) = group.get_mut("hooks").and_then(|h| h.as_array_mut()) {
                    let before = inner.len();
                    inner.retain(|h| !is_our_hook(h));
                    changed |= inner.len() != before;
                }
            }
            let before = arr.len();
            arr.retain(|g| !is_empty_group(g));
            changed |= arr.len() != before;
        }
    }
    for event in events {
        if hooks
            .get(*event)
            .and_then(|v| v.as_array())
            .map(|a| a.is_empty())
            .unwrap_or(false)
        {
            hooks.remove(*event);
        }
    }
    Ok(changed)
}

fn prune_backups(dir: &Path, stem: &str, ext: &str) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut list: Vec<(u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let ms = backup_ms(&name, stem, ext)?;
            Some((ms, e.path()))
        })
        .collect();
    list.sort();
    for (_, p) in list.iter().take(list.len().saturating_sub(BACKUP_MAX)) {
        let _ = fs::remove_file(p);
    }
}

fn backup_file(path: &Path) -> Result<PathBuf, String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("settings")
        .to_string();
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("json")
        .to_string();
    let target = dir.join(format!("{stem}.{}.{ext}.bak", now_ms()));
    fs::copy(path, &target).map_err(|e| format!("备份失败：{e}"))?;
    prune_backups(dir, &stem, &ext);
    Ok(target)
}

/// 认我们自己的备份名：`<stem>.<毫秒>.<ext>.bak`。中间的毫秒必须是纯数字，
/// 免得把用户的 `settings.bak`（没有中段）或别的文件当成我们的。
fn backup_ms(name: &str, stem: &str, ext: &str) -> Option<u64> {
    let rest = name.strip_prefix(&format!("{stem}."))?;
    let middle = rest.strip_suffix(&format!(".{ext}.bak"))?;
    if middle.is_empty() || !middle.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    middle.parse().ok()
}

/// 删掉某份配置旁边由我们生成的备份（`<stem>.<毫秒>.<ext>.bak`），返回删掉的文件。
/// 只认这个命名：用户自己的 `settings.bak` 之类不碰。
fn remove_backups_for(config: &Path) -> Vec<String> {
    let dir = config.parent().unwrap_or(Path::new("."));
    let stem = config
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("settings");
    let ext = config
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("json");
    let prefix = format!("{stem}.");
    let suffix = format!(".{ext}.bak");
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with(&prefix) || !name.ends_with(&suffix) {
            continue;
        }
        let middle = &name[prefix.len()..name.len() - suffix.len()];
        if middle.is_empty() || !middle.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if fs::remove_file(e.path()).is_ok() {
            out.push(e.path().display().to_string());
        }
    }
    out
}

fn install_at(settings: &Path, source: &str) -> Result<InstallReport, String> {
    // 只装了 codex、没有 ~/.claude 的机器也要能装：父目录不存在就建。
    if let Some(dir) = settings.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("建配置目录 {} 失败：{e}", dir.display()))?;
    }
    let events = events_for(source)?.to_vec();
    let existed = settings.exists();
    let disk = if existed {
        Some(
            fs::read_to_string(settings)
                .map_err(|e| format!("读 {} 失败：{e}", settings.display()))?,
        )
    } else {
        None
    };
    let mut root: Value = match &disk {
        Some(t) if !t.trim().is_empty() => serde_json::from_str(t).map_err(|e| {
            format!(
                "{} 不是合法 JSON，已停止，一个字节都没写：{e}",
                settings.display()
            )
        })?,
        _ => json!({}),
    };
    if !root.is_object() {
        return Err(format!(
            "{} 的顶层不是 JSON 对象，已停止，未写盘",
            settings.display()
        ));
    }
    merge_hooks(&mut root, source)?;
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&root).map_err(|e| format!("序列化失败：{e}"))?
    );
    let differs = disk.as_deref() != Some(text.as_str());
    let backup = if differs && existed {
        Some(backup_file(settings)?.display().to_string())
    } else {
        None
    };
    if differs {
        atomic_write(settings, &text)?;
    }
    let command = hook_command(&exe_path(), source, events[0]);
    Ok(InstallReport {
        source: source.to_string(),
        config_path: settings.display().to_string(),
        events: events.iter().map(|e| e.to_string()).collect(),
        command,
        changed: differs,
        created: !existed,
        deleted: false,
        backup,
    })
}

fn uninstall_at(settings: &Path, source: &str) -> Result<InstallReport, String> {
    let _events = events_for(source)?.to_vec();
    let existed = settings.exists();
    let disk = if existed {
        fs::read_to_string(settings).map_err(|e| format!("读 {} 失败：{e}", settings.display()))?
    } else {
        return Ok(InstallReport {
            source: source.to_string(),
            config_path: settings.display().to_string(),
            events: Vec::new(),
            command: String::new(),
            changed: false,
            created: false,
            deleted: false,
            backup: None,
        });
    };
    let mut root: Value = serde_json::from_str(&disk)
        .map_err(|e| format!("{} 不是合法 JSON，已停止，未写盘：{e}", settings.display()))?;
    let changed = remove_hooks(&mut root, source)?;
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&root).map_err(|e| format!("序列化失败：{e}"))?
    );
    let backup = if changed && text != disk {
        Some(backup_file(settings)?.display().to_string())
    } else {
        None
    };
    if changed && text != disk {
        atomic_write(settings, &text)?;
    }
    Ok(InstallReport {
        source: source.to_string(),
        config_path: settings.display().to_string(),
        events: Vec::new(),
        command: String::new(),
        changed: changed && text != disk,
        created: false,
        deleted: false,
        backup,
    })
}

fn normalize_sources(sources: &[String]) -> Result<Vec<String>, String> {
    if sources.is_empty() {
        return Ok(SOURCES.iter().map(|s| s.to_string()).collect());
    }
    let mut out = Vec::new();
    for s in sources {
        let s = s.trim().to_lowercase();
        if !SOURCES.contains(&s.as_str()) {
            return Err(format!("未知来源：{s}（只支持 claude / codex）"));
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    Ok(out)
}

/// 装 hook：幂等合并两个宿主各自的配置，并记下「建了什么、备份了什么」，
/// 卸载 / 清理时才知道哪些痕迹是我们的。
pub fn install(sources: &[String]) -> Result<Vec<InstallReport>, String> {
    let mut state = load_install_state();
    state.schema_version = 1;
    let mut out = Vec::new();
    // 一个来源失败不挡住另一个：只有 codex、没有 claude 的机器也要能装；
    // 失败全部收集起来，装成功的照常记入安装记录。
    let mut errors = Vec::new();
    for s in normalize_sources(sources)? {
        let p = match config_path_for(&s) {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("{s}：{e}"));
                continue;
            }
        };
        let report = match install_at(&p, &s) {
            Ok(r) => r,
            Err(e) => {
                errors.push(format!("{s}：{e}"));
                continue;
            }
        };
        let rec = state.sources.entry(s.clone()).or_default();
        rec.config = report.config_path.clone();
        rec.created = rec.created || report.created;
        if let Some(b) = &report.backup {
            if !rec.backups.contains(b) {
                rec.backups.push(b.clone());
            }
        }
        out.push(report);
    }
    save_install_state(&state)?;
    if !out.is_empty() {
        // 明确跑一次安装就等于重新启用：清掉「用户清理过」与「用户卸过」的标记
        let _ = fs::remove_file(disabled_marker());
        let _ = fs::remove_file(off_marker());
    }
    if !errors.is_empty() {
        return Err(if out.is_empty() {
            errors.join("；")
        } else {
            format!("部分来源没装上（其余已装）：{}", errors.join("；"))
        });
    }
    Ok(out)
}

pub fn uninstall(sources: &[String]) -> Result<Vec<InstallReport>, String> {
    let mut state = load_install_state();
    let mut out = Vec::new();
    for s in normalize_sources(sources)? {
        let p = config_path_for(&s)?;
        let mut report = uninstall_at(&p, &s)?;
        if let Some(rec) = state.sources.remove(&s) {
            if rec.created && p.exists() {
                report.deleted = drop_if_created_and_empty(&p);
            }
            // 文件都要删了，刚为卸载做的备份没有意义，跟着一起删；用户文件保留时才留备份
            if report.deleted {
                if let Some(b) = report.backup.take() {
                    let _ = fs::remove_file(b);
                }
            }
            for b in rec.backups {
                let _ = fs::remove_file(b);
            }
        }
        out.push(report);
    }
    if state.sources.is_empty() {
        let _ = fs::remove_file(install_state_path());
    } else {
        save_install_state(&state)?;
    }
    // 「用户明确卸过」的标记：App 启动时见到它就不再自动补装，
    // 免得用户手动删掉 hook 后重启又被装回去。
    let marker = off_marker();
    if let Some(dir) = marker.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("建状态目录失败：{e}"))?;
    }
    fs::write(&marker, b"uninstalled by user\n").map_err(|e| format!("写标记失败：{e}"))?;
    Ok(out)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanReport {
    pub sources: Vec<InstallReport>,
    /// 删掉的数据文件 / 目录（供 CLI 与 e2e 核对）。
    pub removed: Vec<String>,
    /// 「不再自动安装」标记的位置。
    pub marker: String,
}

/// 彻底清理：永远清全部来源——只撤一个来源却留下全局标记，会让另一个来源
/// 在 App 里也一起消失，比「清一半」更难理解。
pub fn clean() -> Result<CleanReport, String> {
    let uninstalled = uninstall(&[])?;
    let mut removed = Vec::new();
    // 卸载本身可能又备份了一份（宿主文件保留时），加上更早安装留下的：彻底清理全删掉
    for s in SOURCES {
        if let Ok(p) = config_path_for(s) {
            removed.extend(remove_backups_for(&p));
        }
    }
    let targets = vec![
        agents_path(),
        state_dir().join("agents"),
        install_state_path(),
    ];
    for t in targets {
        if !t.exists() {
            continue;
        }
        let ok = if t.is_dir() {
            fs::remove_dir_all(&t)
        } else {
            fs::remove_file(&t)
        };
        ok.map_err(|e| format!("删 {} 失败：{e}", t.display()))?;
        removed.push(t.display().to_string());
    }
    let marker = disabled_marker();
    if let Some(dir) = marker.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("建状态目录失败：{e}"))?;
    }
    fs::write(&marker, b"cleaned by soul-float\n").map_err(|e| format!("写标记失败：{e}"))?;
    // 彻底清理的标记比「手动卸过」更强，旧标记不再需要
    let _ = fs::remove_file(off_marker());
    Ok(CleanReport {
        sources: uninstalled,
        removed,
        marker: marker.display().to_string(),
    })
}

// ---------------------------------------------------------------------------
// 状态查询
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// DSH 会话源：只读 DeepSeek Harness 自己的会话缓存，不装 hook、不写它的文件。
//
// 为什么需要它：hook 只能看见 claude / codex 两个宿主。跑在 DSH / Orca 里的会话既没有
// 独立进程可枚举，也没有稳定窗口标题可解析，唯一的可靠痕迹是 DSH 自己落盘的
// session_projcache（每个会话一个 JSON，带 cwd、标题、回合是否进行中）。
// 读它是「旁听」：没有这个目录就当来源不存在，单条解析失败就跳过，绝不猜 done。
// ---------------------------------------------------------------------------

/// DSH 的状态目录。`SOULFLOAT_DSH_DIR` 供测试和多 profile 用，默认 `~/.dsh`。
pub fn dsh_root() -> Option<PathBuf> {
    if let Some(p) = non_empty_env("SOULFLOAT_DSH_DIR") {
        return Some(PathBuf::from(p));
    }
    home_dir().map(|h| h.join(".dsh"))
}

fn dsh_cache_dir(root: &Path) -> PathBuf {
    root.join("storages")
        .join("session_projcache")
        .join("sessions")
}

/// 进程探测不可用时，会话缓存里最近这段有写入才继续算 DSH 在运行。
const DSH_RECENT_MS: u64 = 12 * 60 * 60 * 1000;
/// 每个来源一次最多显示这么多条会话。
const SESSION_LIMIT: usize = 50;
/// 回合开着但这么久没有新写入：不再敢说「运行中」，降成未知。
const DSH_WORKING_STALE_MS: u64 = 30 * 60 * 1000;
/// 回合刚结束不久才敢说「完成」；再久就只是空闲。
const DSH_DONE_FRESH_MS: u64 = 10 * 60 * 1000;

pub fn dsh_sessions(now: u64) -> Vec<AgentSession> {
    match dsh_root() {
        Some(root) => dsh_sessions_in(&root, now),
        None => Vec::new(),
    }
}

fn dsh_running_in(root: &Path, now: u64) -> bool {
    dsh_sessions_in(root, now)
        .iter()
        .any(|session| now.saturating_sub(session.updated_at) <= DSH_RECENT_MS)
}

/// DSH CLI 没有独立窗口：优先按进程判断（Windows dsh.exe / DeepSeek Harness，macOS pgrep）。
/// 进程探测不可用时退回会话缓存；其它来源的 hook 会话会长期留在 agents.json，不能据此判断运行。
pub fn dsh_running() -> bool {
    if let Some(running) = crate::platform::dsh_cli_running() {
        return running;
    }
    dsh_root().is_some_and(|root| dsh_running_in(&root, now_ms()))
}

fn dsh_str<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr)
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn dsh_num(v: &Value, ptr: &str) -> Option<u64> {
    v.pointer(ptr).and_then(|x| x.as_u64())
}

/// 三态数字：字段缺失 = None；显式 null = Some(None)；数字 = Some(Some(n))。
/// 回合字段靠它区分「回合已经结束」和「这个格式里根本没有回合信息」——
/// 后者必须落 unknown，不能拿 lastTurn 猜成 done。
fn dsh_opt_u64(v: &Value, ptr: &str) -> Option<Option<u64>> {
    match v.pointer(ptr) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(x) => x.as_u64().map(Some),
    }
}

fn dsh_active_questions(v: &Value) -> usize {
    v.pointer("/record/rows/userQuestions/val/questions/active")
        .and_then(|x| x.as_array())
        .map(|a| a.len())
        .unwrap_or(0)
}

/// 标题优先用 DSH 自己起的；没有再退回头一句提示词。
fn dsh_title(v: &Value) -> String {
    let candidates = [
        "/record/rows/title/val",
        "/record/rows/titleInput/val/first/text",
        "/record/rows/titleInput/val/text",
    ];
    for ptr in candidates {
        let Some(raw) = dsh_str(v, ptr) else {
            continue;
        };
        // 提示词可能带 ``` 代码围栏 / markdown 标题：取第一行正文，别把围栏当标题。
        let mut line = raw
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("```") && !l.starts_with('#'));
        if line.is_none() {
            line = raw.lines().map(str::trim).find(|l| !l.is_empty());
        }
        if let Some(line) = line {
            let cleaned = line
                .trim_start_matches("```text")
                .trim_start_matches("```")
                .trim();
            if !cleaned.is_empty() {
                return shorten(cleaned, 80);
            }
        }
    }
    String::new()
}

/// 缓存里值得保留的字段：与「现在几点」无关，状态由时间现算，这样每秒刷新时
/// 不必把几十个会话 JSON 重新解析一遍（面板与角标都要每秒看一次）。
#[derive(Clone, Debug)]
struct DshRaw {
    title: String,
    cwd: String,
    active_questions: usize,
    open_turn: Option<Option<u64>>,
    last_turn: Option<u64>,
    /// 宿主列表里的「更新时间」：会话创建时间、最后一次提问、最后一条消息取最大。
    /// 会话文件 mtime 会随工具输出每秒变化，拿它排序会让列表一直跳。
    created_at: Option<u64>,
    last_prompt_at: Option<u64>,
    last_message_at: Option<u64>,
    /// 子 Agent 会话在 `rows.subagent.identity` 留了身份；侧栏只列会话根，不列子 Agent。
    subagent: bool,
}

fn dsh_parse(v: &Value) -> DshRaw {
    DshRaw {
        title: dsh_title(v),
        cwd: dsh_str(v, "/record/identity/cwd")
            .or_else(|| dsh_str(v, "/record/rows/workingDirectory/val"))
            .unwrap_or("")
            .to_string(),
        active_questions: dsh_active_questions(v),
        open_turn: dsh_opt_u64(v, "/record/rows/turnBoundary/val/openTurnStartSeq"),
        last_turn: dsh_num(v, "/record/rows/turnBoundary/val/lastTurn"),
        created_at: dsh_num(v, "/record/identity/createdAt"),
        last_prompt_at: dsh_num(v, "/record/rows/sessionListMetadata/val/lastPromptAt"),
        last_message_at: dsh_num(v, "/record/rows/timeContext/val/lastMessageTime"),
        subagent: v
            .pointer("/record/rows/subagent/val/identity")
            .and_then(Value::as_object)
            .is_some(),
    }
}

/// (path, mtime, size) → 解析结果。宿主每次写会话都会改 mtime，所以指纹命中就不用重读。
type DshCache = Mutex<Option<HashMap<PathBuf, (u64, u64, DshRaw)>>>;
static DSH_CACHE: DshCache = Mutex::new(None);

fn dsh_cached(path: &Path, updated: u64, size: u64) -> Option<DshRaw> {
    let mut guard = DSH_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some((mtime, len, raw)) = map.get(path) {
        if *mtime == updated && *len == size {
            return Some(raw.clone());
        }
    }
    let text = fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let raw = dsh_parse(&v);
    map.insert(path.to_path_buf(), (updated, size, raw.clone()));
    // 长期运行的 App 不能把换掉的 profile / 早就过期的会话永远攒在内存里：
    // 超过上限就按 mtime 留最新的，不按时间窗口——解析全部文件时，旧会话也可能被用上。
    if map.len() > 2048 {
        let mut times: Vec<u64> = map.values().map(|(mtime, _, _)| *mtime).collect();
        times.sort_unstable_by(|a, b| b.cmp(a));
        let cutoff = times[1023];
        map.retain(|_, (mtime, _, _)| *mtime >= cutoff);
    }
    Some(raw)
}

/// 把 DSH 的回合状态翻译成面板的六态。保守优先：拿不准写 unknown，绝不写 done。
fn dsh_state_raw(raw: &DshRaw, updated: u64, now: u64) -> (String, Option<String>) {
    let idle_for = now.saturating_sub(updated);
    if raw.active_questions > 0 {
        return ("waiting".to_string(), Some("等你回答问题".to_string()));
    }
    match raw.open_turn {
        Some(Some(_)) => {
            if idle_for <= DSH_WORKING_STALE_MS {
                return ("working".to_string(), None);
            }
            (
                "unknown".to_string(),
                Some(format!(
                    "{} 分钟没有新写入，回合可能还开着",
                    idle_for / 60_000
                )),
            )
        }
        Some(None) => {
            // 回合字段明确是 null：回合确实结束了，才允许看 lastTurn。
            if raw.last_turn.unwrap_or(0) > 0 {
                if idle_for <= DSH_DONE_FRESH_MS {
                    return ("done".to_string(), None);
                }
                return ("idle".to_string(), None);
            }
            ("unknown".to_string(), None)
        }
        // 连回合字段都没有：格式变了或还没写全，不知道它处于什么状态。
        None => (
            "unknown".to_string(),
            Some("缓存里没有回合信息".to_string()),
        ),
    }
}

fn dsh_session_from_raw(stem: &str, raw: &DshRaw, updated: u64, now: u64) -> AgentSession {
    let mut title = raw.title.clone();
    if title.is_empty() {
        title = default_title(&raw.cwd, DSH_SOURCE);
    }
    let (state, detail) = dsh_state_raw(raw, updated, now);
    // 与 DSH 宿主列表一致的排序时间。三个字段都缺时才退回文件 mtime（老缓存格式）。
    let order_at = [
        raw.created_at.unwrap_or(0),
        raw.last_prompt_at.unwrap_or(0),
        raw.last_message_at.unwrap_or(0),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    AgentSession {
        id: format!("{DSH_SOURCE}:{stem}"),
        source: DSH_SOURCE.to_string(),
        agent: agent_name(DSH_SOURCE).to_string(),
        session_id: stem.to_string(),
        title,
        cwd: raw.cwd.clone(),
        state,
        updated_at: if order_at > 0 { order_at } else { updated },
        detail,
        history: false,
    }
}

/// DSH 的归档状态不在会话缓存里，而在 `storages/workspace.json` 的
/// `global.archivedSessionIds`；读不到就当一个都没归档。
fn dsh_archived_ids(root: &Path) -> HashSet<String> {
    let path = root.join("storages").join("workspace.json");
    let Ok(text) = fs::read_to_string(path) else {
        return HashSet::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return HashSet::new();
    };
    value
        .pointer("/global/archivedSessionIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn dsh_sessions_in(root: &Path, now: u64) -> Vec<AgentSession> {
    let dir = dsh_cache_dir(root);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let archived = dsh_archived_ids(root);
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if archived.contains(stem) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let Some(updated) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
        else {
            continue;
        };
        let Some(raw) = dsh_cached(&path, updated, size) else {
            // 缓存可能正在被宿主写：这一条读不懂就跳过，不把别的会话也弄没。
            continue;
        };
        // 子 Agent 会话不列：它们数量多，会把真正的会话挤出 50 条上限。
        // DSH 自己的根会话与 Orca ACP 会话没有 subagent.identity，都保留。
        if raw.subagent {
            continue;
        }
        out.push(dsh_session_from_raw(stem, &raw, updated, now));
    }
    sort_sessions(&mut out);
    out
}

// ---------------------------------------------------------------------------
// 本地会话库（只读 SQLite）：WorkBuddy / WorkBuddy AI / Qoder
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
struct DbStamp {
    main_mtime: u64,
    main_size: u64,
    wal_mtime: u64,
    wal_size: u64,
}

fn file_stamp(path: &Path) -> (u64, u64) {
    let Ok(meta) = fs::metadata(path) else {
        return (0, 0);
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    (mtime, meta.len())
}

fn db_stamp(path: &Path) -> DbStamp {
    let (main_mtime, main_size) = file_stamp(path);
    let mut wal = path.as_os_str().to_os_string();
    wal.push("-wal");
    let (wal_mtime, wal_size) = file_stamp(Path::new(&wal));
    DbStamp {
        main_mtime,
        main_size,
        wal_mtime,
        wal_size,
    }
}

type DbCache = Mutex<Option<HashMap<PathBuf, (DbStamp, Vec<AgentSession>)>>>;
static DB_CACHE: DbCache = Mutex::new(None);

fn cached_db_sessions<F>(path: &Path, read: F) -> Vec<AgentSession>
where
    F: FnOnce(&Path) -> Result<Vec<AgentSession>, String>,
{
    let stamp = db_stamp(path);
    {
        let guard = DB_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached, rows)) = guard.as_ref().and_then(|map| map.get(path)) {
            if *cached == stamp {
                return rows.clone();
            }
        }
    }
    match read(path) {
        Ok(rows) => {
            let mut guard = DB_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(HashMap::new);
            map.insert(path.to_path_buf(), (stamp, rows.clone()));
            // Claude 的历史是很多个 JSONL 文件，旧路径不能永远攒在内存里：
            // 超过上限时按文件 mtime 只留最新的 1024 条。
            if map.len() > 2048 {
                let mut recent: Vec<(u64, PathBuf)> = map
                    .iter()
                    .map(|(p, (s, _))| (s.main_mtime, p.clone()))
                    .collect();
                recent.sort_unstable_by_key(|b| std::cmp::Reverse(b.0));
                let keep: HashSet<PathBuf> =
                    recent.into_iter().take(1024).map(|(_, p)| p).collect();
                map.retain(|p, _| keep.contains(p));
            }
            rows
        }
        Err(_) => {
            // 库可能正被宿主写：保留上一次读到的结果，别让列表突然空掉。
            let guard = DB_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .as_ref()
                .and_then(|map| map.get(path))
                .map(|(_, rows)| rows.clone())
                .unwrap_or_default()
        }
    }
}

fn open_readonly_db(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    let _ = conn.busy_timeout(Duration::from_millis(200));
    Ok(conn)
}

fn workbuddy_sessions_from_db(path: &Path, source: &str) -> Result<Vec<AgentSession>, String> {
    let conn = open_readonly_db(path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id,
                    COALESCE(NULLIF(TRIM(custom_title), ''), NULLIF(TRIM(title), ''), ''),
                    COALESCE(cwd, ''),
                    COALESCE(last_activity_at, updated_at, created_at, 0)
             FROM sessions
             WHERE deleted_at IS NULL
             ORDER BY COALESCE(last_activity_at, updated_at, created_at, 0) DESC
             LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![SESSION_LIMIT as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let agent = agent_name(source).to_string();
    let mut out = Vec::new();
    for row in rows {
        let (id, title, cwd, updated) = row.map_err(|e| e.to_string())?;
        out.push(AgentSession {
            id: format!("{source}:{id}"),
            source: source.to_string(),
            agent: agent.clone(),
            session_id: id,
            title: if title.is_empty() {
                "未命名会话".to_string()
            } else {
                title
            },
            cwd,
            state: "unknown".to_string(),
            updated_at: updated.max(0) as u64,
            detail: None,
            history: false,
        });
    }
    Ok(out)
}

fn qoder_sessions_from_db(path: &Path) -> Result<Vec<AgentSession>, String> {
    let conn = open_readonly_db(path)?;
    let mut stmt = conn
        .prepare(
            "SELECT session_id,
                    COALESCE(NULLIF(TRIM(title), ''), ''),
                    COALESCE(cwd, ''),
                    COALESCE(updated_at, created_at, 0)
             FROM chat_sessions
             WHERE COALESCE(archived, 0) = 0 AND deleted_at IS NULL
             ORDER BY COALESCE(updated_at, created_at, 0) DESC
             LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![SESSION_LIMIT as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let agent = agent_name("qoder").to_string();
    let mut out = Vec::new();
    for row in rows {
        let (id, title, cwd, updated) = row.map_err(|e| e.to_string())?;
        out.push(AgentSession {
            id: format!("qoder:{id}"),
            source: "qoder".to_string(),
            agent: agent.clone(),
            session_id: id,
            title: if title.is_empty() {
                "未命名会话".to_string()
            } else {
                title
            },
            cwd,
            state: "unknown".to_string(),
            updated_at: updated.max(0) as u64,
            detail: None,
            history: false,
        });
    }
    Ok(out)
}

fn app_data_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        non_empty_env("APPDATA")
            .map(PathBuf::from)
            .into_iter()
            .collect()
    } else if cfg!(target_os = "macos") {
        home_dir()
            .map(|home| home.join("Library/Application Support"))
            .into_iter()
            .collect()
    } else if let Some(config) = non_empty_env("XDG_CONFIG_HOME") {
        vec![PathBuf::from(config)]
    } else {
        home_dir()
            .map(|home| home.join(".config"))
            .into_iter()
            .collect()
    }
}

fn workbuddy_db_paths() -> Vec<(&'static str, PathBuf)> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    [
        ("workbuddy", ".workbuddy"),
        ("workbuddy-ai", ".workbuddy-ai"),
    ]
    .into_iter()
    .map(|(source, dir)| (source, home.join(dir).join("workbuddy.db")))
    .filter(|(_, path)| path.is_file())
    .collect()
}

fn qoder_db_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in app_data_roots() {
        for name in [
            "com.qoder.app.stable",
            "com.qodercn.app.stable",
            "Qoder",
            "Qoder CN",
        ] {
            let path = root.join(name).join("main.sqlite");
            if path.is_file() {
                out.push(path);
            }
        }
    }
    out
}

fn workbuddy_sessions() -> Vec<AgentSession> {
    let mut out = Vec::new();
    for (source, path) in workbuddy_db_paths() {
        out.extend(cached_db_sessions(&path, |path| {
            workbuddy_sessions_from_db(path, source)
        }));
    }
    out
}

fn qoder_sessions() -> Vec<AgentSession> {
    let mut out = Vec::new();
    for path in qoder_db_paths() {
        out.extend(cached_db_sessions(&path, qoder_sessions_from_db));
    }
    out
}

// ---------------------------------------------------------------------------
// Claude / Codex 本地历史会话（只读兜底）
//
// hook 只记录接入后的回合；宿主自己的历史库里有更早的会话。这里照 WorkBuddy 的
// 只读方式旁听：读不到就返回空，不写宿主文件；状态一律 unknown（历史记录
// 不能冒充实时回合状态）。同一个 id 如果已经有 hook 会话，合并时以 hook 为准。
// ---------------------------------------------------------------------------

/// 每个来源最多扫描这么多份历史文件（解析结果按 path+mtime+size 缓存）。
const CLAUDE_HISTORY_SCAN: usize = 100;
/// 每个 Claude 历史文件只读前面这么多行找标题/cwd，避免大 transcript 拖慢巡检。
const CLAUDE_HISTORY_LINES: usize = 200;

/// Codex 的会话索引库：`$CODEX_HOME/state_<n>.sqlite`，优先版本号最大的一个。
fn codex_state_db_paths_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(version) = name
            .strip_prefix("state_")
            .and_then(|s| s.strip_suffix(".sqlite"))
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            found.push((version, entry.path()));
        }
    }
    found.sort_by_key(|b| std::cmp::Reverse(b.0));
    found.into_iter().map(|(_, path)| path).collect()
}

fn codex_state_db_paths() -> Vec<PathBuf> {
    codex_state_db_paths_in(&codex_home_dir())
}

fn codex_history_sessions_from_db(path: &Path) -> Result<Vec<AgentSession>, String> {
    let conn = open_readonly_db(path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id,
                    COALESCE(NULLIF(TRIM(name), ''), NULLIF(TRIM(title), ''), ''),
                    COALESCE(cwd, ''),
                    COALESCE(NULLIF(updated_at_ms, 0), updated_at * 1000, 0)
             FROM threads
             WHERE COALESCE(archived, 0) = 0
               AND COALESCE(thread_source, '') IN ('', 'user')
             ORDER BY COALESCE(NULLIF(updated_at_ms, 0), updated_at * 1000, 0) DESC, id DESC
             LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![SESSION_LIMIT as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let agent = agent_name("codex").to_string();
    let mut out = Vec::new();
    for row in rows {
        let (id, title, cwd, updated) = row.map_err(|e| e.to_string())?;
        if id.trim().is_empty() {
            continue;
        }
        out.push(AgentSession {
            id: format!("codex:{id}"),
            source: "codex".to_string(),
            agent: agent.clone(),
            session_id: id,
            title: if title.trim().is_empty() {
                default_title(&cwd, "codex")
            } else {
                shorten(&title, 80)
            },
            cwd,
            state: "unknown".to_string(),
            updated_at: updated.max(0) as u64,
            detail: None,
            history: true,
        });
    }
    Ok(out)
}

fn codex_history_sessions() -> Vec<AgentSession> {
    // 只看版本号最大的那一份索引库：旧版残留不补位，免得已经清掉的会话又冒出来。
    let Some(path) = codex_state_db_paths().into_iter().next() else {
        return Vec::new();
    };
    cached_db_sessions(&path, codex_history_sessions_from_db)
}

fn collect_claude_history_files(dir: &Path, depth: usize, out: &mut Vec<(u64, u64, PathBuf)>) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if entry.file_name().to_string_lossy() == "subagents" {
                continue;
            }
            collect_claude_history_files(&entry.path(), depth + 1, out);
        } else if ft.is_file() && entry.path().extension().and_then(|s| s.to_str()) == Some("jsonl")
        {
            if entry.file_name().to_string_lossy().starts_with("agent-") {
                continue;
            }
            let (mtime, size) = file_stamp(&entry.path());
            if size > 0 {
                out.push((mtime, size, entry.path()));
            }
        }
    }
}

fn claude_content_text(v: &Value) -> String {
    let pieces: Vec<&str> = match v {
        Value::String(s) => vec![s.as_str()],
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect(),
        _ => Vec::new(),
    };
    // 逐块过滤：有的文件先塞一块 <system-reminder>，不能因此把后面的真提示词也丢掉。
    pieces
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('<'))
        .collect::<Vec<_>>()
        .join(" ")
}

fn claude_history_from_file(path: &Path) -> Result<Vec<AgentSession>, String> {
    let Some(session_id) = path.file_stem().and_then(|s| s.to_str()) else {
        return Ok(Vec::new());
    };
    if session_id.trim().is_empty() {
        return Ok(Vec::new());
    }
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let mut summary: Option<String> = None;
    let mut prompt: Option<String> = None;
    let mut cwd = String::new();
    let mut has_record = false;
    for line in reader.lines().take(CLAUDE_HISTORY_LINES) {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(kind) = v.get("type").and_then(Value::as_str) else {
            continue;
        };
        if !matches!(kind, "summary" | "user" | "assistant" | "system") {
            continue;
        }
        has_record = true;
        if cwd.is_empty() {
            if let Some(c) = v.get("cwd").and_then(Value::as_str) {
                cwd = c.trim().to_string();
            }
        }
        match kind {
            "summary" => {
                if summary.is_none() {
                    summary = v
                        .get("summary")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
            }
            "user"
                if prompt.is_none()
                    && !v.get("isMeta").and_then(Value::as_bool).unwrap_or(false)
                    && !v
                        .get("isSidechain")
                        .and_then(Value::as_bool)
                        .unwrap_or(false) =>
            {
                if let Some(content) = v.pointer("/message/content").or_else(|| v.get("content")) {
                    let text = claude_content_text(content);
                    if !text.is_empty() {
                        prompt = Some(text);
                    }
                }
            }
            _ => {}
        }
    }
    if !has_record {
        return Ok(Vec::new());
    }
    let (updated, _) = file_stamp(path);
    let title = summary
        .or(prompt)
        .map(|t| shorten(&t, 80))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| default_title(&cwd, "claude"));
    Ok(vec![AgentSession {
        id: format!("claude:{session_id}"),
        source: "claude".to_string(),
        agent: agent_name("claude").to_string(),
        session_id: session_id.to_string(),
        title,
        cwd,
        state: "unknown".to_string(),
        updated_at: updated,
        detail: None,
        history: true,
    }])
}

fn claude_history_sessions_in(projects: &Path) -> Vec<AgentSession> {
    let mut files = Vec::new();
    collect_claude_history_files(projects, 0, &mut files);
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    files.truncate(CLAUDE_HISTORY_SCAN);
    let mut out = Vec::new();
    for (_, _, path) in files {
        out.extend(cached_db_sessions(&path, claude_history_from_file));
    }
    sort_sessions(&mut out);
    out
}

fn claude_history_sessions() -> Vec<AgentSession> {
    claude_history_sessions_in(&claude_home_dir().join("projects"))
}

fn local_store_available() -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    out.insert(
        DSH_SOURCE.to_string(),
        dsh_root()
            .map(|root| dsh_cache_dir(&root).is_dir())
            .unwrap_or(false),
    );
    let home = home_dir();
    for (source, dir) in [
        ("workbuddy", ".workbuddy"),
        ("workbuddy-ai", ".workbuddy-ai"),
    ] {
        out.insert(
            source.to_string(),
            home.as_ref()
                .map(|home| home.join(dir).join("workbuddy.db").is_file())
                .unwrap_or(false),
        );
    }
    out.insert("qoder".to_string(), !qoder_db_paths().is_empty());
    out
}

#[cfg(test)]
fn dsh_state(v: &Value, updated: u64, now: u64) -> (String, Option<String>) {
    dsh_state_raw(&dsh_parse(v), updated, now)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledSource {
    pub source: String,
    pub config_path: String,
    pub exists: bool,
    /// 已经装上的事件（只数我们自己的 command）。
    pub events: Vec<String>,
    /// 装上了，但命令里的路径不是当前这个二进制（换了构建目录 / 挪了 App）。
    /// 这种状态下事件永远到不了，必须让人看见「已接入」是假的。
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub agents_path: String,
    pub events_dir: String,
    pub pending_events: usize,
    pub file: AgentsFile,
    pub installed: Vec<InstalledSource>,
    /// 用户清理过、App 不再自动安装（会话数据与安装记录都已删）。
    pub disabled: bool,
    /// 用户手动移除过 hook、App 不再自动补装，但采集的会话数据还在。
    pub off: bool,
    pub state_dir: String,
}

/// 面板一次性读取的视图：会话 + 安装情况 + 是否被关掉。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsView {
    pub schema_version: u32,
    pub updated_at: u64,
    pub path: String,
    pub state_dir: String,
    pub sessions: Vec<AgentSession>,
    /// 全部 waiting 会话（不按来源截断），给 Agent 待办角标与待办页用。
    pub todo_sessions: Vec<AgentSession>,
    pub installed: Vec<InstalledSource>,
    pub disabled: bool,
    /// 只读本地会话库的来源是否可用：存在但没会话，与「这台机器没有这个来源」是两回事。
    pub store_available: BTreeMap<String, bool>,
}

pub fn view() -> AgentsView {
    let agents = agents_path();
    let file = read_agents(&agents);
    let disabled = disabled();
    let all = sessions_with_live(&file.sessions, now_ms(), disabled);
    let todo_sessions = waiting_sessions(&all);
    let sessions = finalize_sessions(all);
    AgentsView {
        schema_version: SCHEMA_VERSION,
        updated_at: file.updated_at,
        path: agents.display().to_string(),
        state_dir: state_dir().display().to_string(),
        sessions,
        todo_sessions,
        installed: SOURCES.iter().map(|s| installed_for(s)).collect(),
        disabled,
        store_available: local_store_available(),
    }
}

/// 现场读到的会话（DSH / 本地库 / 历史兜底）并进落盘的 hook 会话。
/// 同一个 id 以落盘数据为准（hook 事件比缓存旁听更准）。
fn merge_sessions(mut sessions: Vec<AgentSession>, live: Vec<AgentSession>) -> Vec<AgentSession> {
    for session in live {
        if !sessions.iter().any(|s| s.id == session.id) {
            sessions.push(session);
        }
    }
    sessions
}

/// 面板要看的完整会话表 = 落盘的 hook 会话 + 现场读到的 DSH / 本地库 / 历史会话。
fn sessions_with_live(persisted: &[AgentSession], now: u64, disabled: bool) -> Vec<AgentSession> {
    let mut live = dsh_sessions(now);
    live.extend(workbuddy_sessions());
    live.extend(qoder_sessions());
    // 彻底清理后不再访问两个 hook 宿主的历史；仅移除 hook 不影响只读历史。
    if disabled {
        return live;
    }
    let Some(history) = read_history_while_enabled(
        self::disabled,
        codex_history_sessions,
        claude_history_sessions,
    ) else {
        return live;
    };
    live.extend(history);
    merge_sessions(persisted.to_vec(), live)
}

// 轮询期间可能从面板或 CLI 彻底清理。每次访问前重查，清理时丢弃整批旧结果。
fn read_history_while_enabled(
    is_disabled: impl Fn() -> bool,
    codex: impl FnOnce() -> Vec<AgentSession>,
    claude: impl FnOnce() -> Vec<AgentSession>,
) -> Option<Vec<AgentSession>> {
    if is_disabled() {
        return None;
    }
    let mut rows = codex();
    if is_disabled() {
        return None;
    }
    rows.extend(claude());
    (!is_disabled()).then_some(rows)
}

/// 给 CLI 用的完整会话表（与面板同一份逻辑，避免出现第二个事实源）。
pub fn sessions() -> Vec<AgentSession> {
    let file = read_agents(&agents_path());
    finalize_sessions(sessions_with_live(&file.sessions, now_ms(), disabled()))
}

/// 按 id 找会话：与面板同一份合并表（含现场读到的 DSH 会话），
/// 否则点 DSH 那一行会得到「会话不在列表里」。
pub fn find_session(id: &str) -> Option<AgentSession> {
    sessions().into_iter().find(|s| s.id == id)
}

fn installed_for(source: &str) -> InstalledSource {
    let config_path = config_path_for(source).unwrap_or_default();
    let mut out = InstalledSource {
        source: source.to_string(),
        config_path: config_path.display().to_string(),
        exists: config_path.exists(),
        events: Vec::new(),
        stale: false,
        problem: None,
    };
    let Ok(text) = fs::read_to_string(&config_path) else {
        // 文件存在却读不出来（权限 / IO）：不能当成「没接入」，否则点安装才看到真正的错。
        if out.exists {
            out.problem = Some("读配置失败（权限或文件损坏）".to_string());
        }
        return out;
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            out.problem = Some(format!("配置不是合法 JSON：{e}"));
            return out;
        }
    };
    let Some(hooks) = root.get("hooks").and_then(|h| h.as_object()) else {
        return out;
    };
    if let Ok(events) = events_for(source) {
        for event in events {
            let has = hooks
                .get(*event)
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter().any(|g| {
                        g.get("hooks")
                            .and_then(|h| h.as_array())
                            .map(|hs| hs.iter().any(is_our_hook))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false);
            if has {
                out.events.push((*event).to_string());
            }
        }
    }
    // 「装上了」不等于「能用」：命令里存的是安装那天的绝对路径。路径换地方但文件还在时
    // 不算坏（旧副本写的事件同一个 schema、同一个状态目录）；文件被删了才是真的永不到事件。
    let broken: Vec<String> = our_commands(&root, source)
        .into_iter()
        .filter(|c| hook_binary_missing(c))
        .collect();
    if !broken.is_empty() {
        out.stale = true;
        if out.problem.is_none() {
            out.problem = Some(format!(
                "hook 指向的可执行文件不存在（{}），点「安装 / 修复」改写成本机当前版本",
                command_exe(&broken[0])
            ));
        }
    }
    out
}

pub fn status() -> StatusReport {
    let agents = agents_path();
    StatusReport {
        agents_path: agents.display().to_string(),
        events_dir: events_dir().display().to_string(),
        pending_events: pending_events(),
        file: read_agents(&agents),
        installed: SOURCES.iter().map(|s| installed_for(s)).collect(),
        disabled: disabled(),
        off: off(),
        state_dir: state_dir().display().to_string(),
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let p =
            std::env::temp_dir().join(format!("soulfloat-agents-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn put_event(events: &Path, ms: u64, source: &str, name: &str, payload: Value) {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let p = events.join(format!("{ms:013}-{source}-{name}-a{n:07}.evt"));
        fs::write(p, payload.to_string()).unwrap();
    }

    fn base_events(state: &Path) -> PathBuf {
        let d = events_root(state);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn 事件文件名能解析出时间与来源() {
        let (at, source, name) = parse_stem("1733846400000-codex-Stop-abcdef12").unwrap();
        assert_eq!(at, 1_733_846_400_000);
        assert_eq!(source, "codex");
        assert_eq!(name, "Stop");
        assert!(
            parse_stem("173384640000-codex-Stop-x").is_none(),
            "位数不对要拒收"
        );
        assert!(
            parse_stem("1733846400000-other-Stop-x").is_none(),
            "未知来源要拒收"
        );
        assert!(
            parse_stem("1733846400000-codex--x").is_none(),
            "空事件名要拒收"
        );
    }

    #[test]
    fn 状态映射覆盖六态且未知事件不猜成完成() {
        assert_eq!(state_for("SessionStart"), Some("idle"));
        assert_eq!(state_for("UserPromptSubmit"), Some("working"));
        assert_eq!(state_for("PermissionRequest"), Some("waiting"));
        assert_eq!(state_for("Stop"), Some("done"));
        assert_eq!(state_for("Interrupt"), Some("blocked"));
        assert_eq!(state_for("StopFailure"), Some("blocked"));
        assert_eq!(state_for("MysteryEvent"), None, "没见过的名字必须保持未知");
        for s in STATES {
            assert!(!s.is_empty());
        }
    }

    #[test]
    fn 一组事件按时间收敛到最终状态() {
        let state = tmpdir("converge");
        let events = base_events(&state);
        put_event(
            &events,
            1_000,
            "claude",
            "SessionStart",
            json!({"session_id":"s1","cwd":"/w/app"}),
        );
        put_event(
            &events,
            2_000,
            "claude",
            "UserPromptSubmit",
            json!({"session_id":"s1","cwd":"/w/app","prompt":"修一下登录"}),
        );
        put_event(&events, 3_000, "claude", "Stop", json!({"session_id":"s1"}));
        let r = poll_in(&state).unwrap();
        assert_eq!(r.events_processed, 3);
        assert_eq!(r.file.sessions.len(), 1);
        let s = &r.file.sessions[0];
        assert_eq!(s.state, "done");
        assert_eq!(s.title, "修一下登录");
        assert_eq!(s.agent, "Claude Code");
        assert_eq!(s.id, "claude:s1");
        assert!(r.changed);
        // 落盘必须是完整 JSON 且没有残留临时文件
        let text = fs::read_to_string(state.join("agents.json")).unwrap();
        assert!(serde_json::from_str::<AgentsFile>(&text).is_ok());
        assert!(!state.join("agents.json.tmp").exists());
        assert_eq!(pending_events_in(&events), 0);
    }

    fn pending_events_in(dir: &Path) -> usize {
        list_events(dir).len()
    }

    #[test]
    fn 认领过的事件不会被第二个读侧重放() {
        let state = tmpdir("claim");
        let events = base_events(&state);
        put_event(
            &events,
            now_ms(),
            "codex",
            "UserPromptSubmit",
            json!({"session_id":"c1"}),
        );
        let first = poll_in(&state).unwrap();
        assert_eq!(first.events_processed, 1);
        let second = poll_in(&state).unwrap();
        assert_eq!(second.events_processed, 0, "同一份事件只能被消费一次");
        assert_eq!(second.file.sessions.len(), 1);
    }

    #[test]
    fn 未知事件显示成_unknown_而不是_done() {
        let state = tmpdir("unknown");
        let events = base_events(&state);
        put_event(
            &events,
            1_000,
            "claude",
            "MysteryEvent",
            json!({"session_id":"s9"}),
        );
        let r = poll_in(&state).unwrap();
        assert_eq!(r.file.sessions[0].state, "unknown");
        assert_ne!(r.file.sessions[0].state, "done");
    }

    #[test]
    fn 会话结束会把会话从状态文件里删掉() {
        let state = tmpdir("end");
        let events = base_events(&state);
        put_event(
            &events,
            1_000,
            "claude",
            "UserPromptSubmit",
            json!({"session_id":"s1"}),
        );
        put_event(
            &events,
            2_000,
            "claude",
            "SessionEnd",
            json!({"session_id":"s1"}),
        );
        let r = poll_in(&state).unwrap();
        assert!(r.file.sessions.is_empty());
    }

    #[test]
    fn working_超时降级成_unknown_绝不降成_done() {
        let state = tmpdir("timeout");
        let events = base_events(&state);
        let old = now_ms().saturating_sub(WORKING_TIMEOUT_MS + 60_000);
        put_event(
            &events,
            old,
            "claude",
            "UserPromptSubmit",
            json!({"session_id":"s1"}),
        );
        let r = poll_in(&state).unwrap();
        assert_eq!(r.file.sessions[0].state, "unknown");
        assert_ne!(r.file.sessions[0].state, "done");
    }

    #[test]
    fn 待批准不会被_keepalive_事件顶掉() {
        let state = tmpdir("waiting");
        let events = base_events(&state);
        put_event(
            &events,
            1_000,
            "claude",
            "UserPromptSubmit",
            json!({"session_id":"s1"}),
        );
        put_event(
            &events,
            2_000,
            "claude",
            "PermissionRequest",
            json!({"session_id":"s1","tool_name":"Bash"}),
        );
        put_event(
            &events,
            3_000,
            "claude",
            "PostToolUse",
            json!({"session_id":"s1"}),
        );
        let r = poll_in(&state).unwrap();
        assert_eq!(r.file.sessions[0].state, "waiting");
        assert_eq!(r.file.sessions[0].detail.as_deref(), Some("等待批准：Bash"));
    }

    #[test]
    fn 没有_session_id_的事件落到_anonymous_会话并留下原因() {
        let state = tmpdir("anon");
        let events = base_events(&state);
        put_event(&events, 1_000, "codex", "Stop", json!({}));
        let r = poll_in(&state).unwrap();
        let s = &r.file.sessions[0];
        assert_eq!(s.state, "done");
        assert!(s.detail.as_deref().unwrap_or("").contains("session_id"));
    }

    #[test]
    fn 排序只看最近活跃_不按状态跳来跳去() {
        let mut list = vec![
            AgentSession {
                id: "a".into(),
                source: "claude".into(),
                agent: "Claude".into(),
                session_id: "a".into(),
                title: String::new(),
                cwd: String::new(),
                state: "unknown".into(),
                updated_at: 9,
                detail: None,
                history: false,
            },
            AgentSession {
                id: "b".into(),
                source: "claude".into(),
                agent: "Claude".into(),
                session_id: "b".into(),
                title: String::new(),
                cwd: String::new(),
                state: "waiting".into(),
                updated_at: 1,
                detail: None,
                history: false,
            },
            AgentSession {
                id: "c".into(),
                source: "claude".into(),
                agent: "Claude".into(),
                session_id: "c".into(),
                title: String::new(),
                cwd: String::new(),
                state: "working".into(),
                updated_at: 5,
                detail: None,
                history: false,
            },
        ];
        sort_sessions(&mut list);
        let order: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            order,
            vec!["a", "c", "b"],
            "最近更新的排前面，状态不参与排序"
        );
    }

    fn seed(settings: &Path, value: Value) {
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(settings, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    }

    #[test]
    fn 安装是幂等的且不会踩掉别人已经装的_hook() {
        let dir = tmpdir("install-conf");
        let settings = dir.join("settings.json");
        seed(
            &settings,
            json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo 别人的"}]}]}}),
        );

        let first = install_at(&settings, "claude").unwrap();
        assert!(first.changed && !first.created);
        let after_first = fs::read_to_string(&settings).unwrap();

        let second = install_at(&settings, "claude").unwrap();
        assert!(!second.changed, "内容一样就不该重写");
        assert_eq!(after_first, fs::read_to_string(&settings).unwrap());

        let root: Value = serde_json::from_str(&after_first).unwrap();
        let stop = root["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2, "别人的组 + 我们的一组，不能越装越多");
        assert!(after_first.contains("echo 别人的"));
        let ours = after_first.matches("--agents-event").count();
        assert_eq!(ours, CLAUDE_EVENTS.len(), "每个事件只装一条");
        let cmd = stop
            .iter()
            .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
            .find(is_our_hook)
            .and_then(|h| h["command"].as_str().map(str::to_string))
            .unwrap();
        assert!(cmd.ends_with("--agents-event claude Stop"), "{cmd}");
        assert!(
            cmd.to_lowercase().contains("soul"),
            "库里要指向自己的可执行文件：{cmd}"
        );
    }

    #[test]
    fn 接收器原子落盘且文件名可回放() {
        let state = tmpdir("recv");
        let p = record_event_in(
            &state,
            "codex",
            "PermissionRequest",
            br#"{"session_id":"r1"}"#,
        )
        .unwrap();
        assert_eq!(p.extension().and_then(|s| s.to_str()), Some("evt"));
        let stem = p.file_stem().unwrap().to_str().unwrap();
        let (at, source, name) = parse_stem(stem).unwrap();
        assert_eq!((source, name), ("codex", "PermissionRequest"));
        assert!(at > 1_700_000_000_000);
        assert_eq!(fs::read_to_string(&p).unwrap(), r#"{"session_id":"r1"}"#);
        // 目录里不许留 .tmp
        let leftovers: Vec<_> = fs::read_dir(events_root(&state))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("tmp"))
            .collect();
        assert!(leftovers.is_empty());
        // 空 stdin 也能落，且落的是合法 JSON
        let q = record_event_in(&state, "claude", "Stop", b"").unwrap();
        assert_eq!(fs::read_to_string(&q).unwrap(), "{}");
        // 未知来源不写盘
        assert!(record_event_in(&state, "gemini", "Stop", b"{}").is_err());
        // 名字里带脏字符会被洗掉，不会逃出目录
        let r = record_event_in(&state, "claude", "../Stop-9", b"{}").unwrap();
        let (_, _, name) = parse_stem(r.file_stem().unwrap().to_str().unwrap()).unwrap();
        assert_eq!(name, "Stop");
    }

    #[test]
    fn 卸载只删自己的_hook() {
        let dir = tmpdir("uninstall-conf");
        let settings = dir.join("settings.json");
        seed(
            &settings,
            json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo 别人的"}]}]}}),
        );
        install_at(&settings, "claude").unwrap();
        let r = uninstall_at(&settings, "claude").unwrap();
        assert!(r.changed);
        let text = fs::read_to_string(&settings).unwrap();
        assert!(text.contains("echo 别人的"), "别人的 hook 必须留着");
        assert!(!text.contains("--agents-event"), "自己的要删干净");
        // 再卸一次：没东西可删，不该报错也不该改文件
        let again = uninstall_at(&settings, "claude").unwrap();
        assert!(!again.changed);
    }

    #[test]
    fn 配置不是合法_json_时一个字节都不写() {
        let dir = tmpdir("badjson-conf");
        let settings = dir.join("settings.json");
        fs::write(&settings, "{ 这不是 json").unwrap();
        let before = fs::read_to_string(&settings).unwrap();
        let e = install_at(&settings, "claude").unwrap_err();
        assert!(e.contains("不是合法 JSON"));
        assert_eq!(before, fs::read_to_string(&settings).unwrap());
    }

    #[test]
    fn 彻底清理只删自己生成的备份() {
        let dir = tmpdir("sweep");
        let cfg = dir.join("settings.json");
        fs::write(&cfg, "{}").unwrap();
        fs::write(dir.join("settings.1700000000000.json.bak"), "a").unwrap();
        fs::write(dir.join("settings.1700000000001.json.bak"), "b").unwrap();
        fs::write(dir.join("settings.bak"), "user").unwrap();
        fs::write(dir.join("other.1700000000002.json.bak"), "other").unwrap();

        let removed = remove_backups_for(&cfg);
        assert_eq!(removed.len(), 2, "两份带毫秒的备份都要删");
        assert!(
            dir.join("settings.bak").exists(),
            "用户自己的 settings.bak 不碰"
        );
        assert!(
            dir.join("other.1700000000002.json.bak").exists(),
            "别的配置的备份不碰"
        );
    }

    #[test]
    fn 备份最多留十份() {
        let dir = tmpdir("backup");
        let f = dir.join("settings.json");
        fs::write(&f, "{}").unwrap();
        for _ in 0..15 {
            backup_file(&f).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let backups = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
            .count();
        assert!(backups <= BACKUP_MAX, "备份数 {backups} 超过上限");
    }

    #[test]
    fn 状态文件按原子写落盘且内容可解析() {
        let state = tmpdir("atomic");
        let events = base_events(&state);
        put_event(
            &events,
            1_000,
            "claude",
            "SessionStart",
            json!({"session_id":"s1"}),
        );
        poll_in(&state).unwrap();
        let agents = state.join("agents.json");
        let text = fs::read_to_string(&agents).unwrap();
        let parsed: AgentsFile = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.schema_version, SCHEMA_VERSION);
        assert_eq!(parsed.sessions.len(), 1);
        assert!(!state.join("agents.json.tmp").exists());
    }

    #[test]
    fn 坏事件被挪到_bad_目录不挡住后面的好事件() {
        let state = tmpdir("bad-event");
        let events = base_events(&state);
        fs::write(
            events.join(format!("{:013}-claude-Stop-x.evt", 1_000)),
            "not json",
        )
        .unwrap();
        put_event(&events, 2_000, "claude", "Stop", json!({"session_id":"ok"}));
        let r = poll_in(&state).unwrap();
        assert_eq!(r.events_failed, 1);
        assert_eq!(r.events_processed, 1);
        assert_eq!(r.file.sessions.len(), 1);
        assert!(events.join("bad").exists());
    }

    #[test]
    fn 两个来源互不干扰() {
        let state = tmpdir("two-sources");
        let events = base_events(&state);
        let now = now_ms();
        put_event(
            &events,
            now,
            "claude",
            "UserPromptSubmit",
            json!({"session_id":"a"}),
        );
        put_event(
            &events,
            now + 1,
            "codex",
            "PermissionRequest",
            json!({"session_id":"b"}),
        );
        let r = poll_in(&state).unwrap();
        assert_eq!(r.file.sessions.len(), 2);
        assert_eq!(r.file.sessions[0].state, "waiting", "待批准置顶");
        assert_eq!(r.file.sessions[1].state, "working");
        assert_eq!(r.file.sessions[1].agent, "Claude Code");
        assert_eq!(r.file.sessions[0].agent, "Codex");
    }

    // ------------------------------------------------------------------
    // DSH 会话源
    // ------------------------------------------------------------------

    fn write_dsh_session(root: &Path, name: &str, body: Value) -> PathBuf {
        let dir = dsh_cache_dir(root);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.json"));
        fs::write(&path, serde_json::to_string_pretty(&body).unwrap()).unwrap();
        path
    }

    fn write_workbuddy_db(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY, title TEXT, custom_title TEXT, cwd TEXT,
                created_at INTEGER, updated_at INTEGER, last_activity_at INTEGER,
                deleted_at INTEGER
            );",
        )
        .unwrap();
        for (id, title, custom, cwd, at, deleted) in [
            ("deleted", "删除的", None, "/w/del", 300, Some(300)),
            ("old", "旧的", None, "/w/old", 100, None),
            (
                "custom",
                "原标题",
                Some("自定义标题"),
                "/w/custom",
                150,
                None,
            ),
            ("new", "新的", None, "/w/new", 200, None),
        ] {
            conn.execute(
                "INSERT INTO sessions
                    (id, title, custom_title, cwd, created_at, updated_at, last_activity_at, deleted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5, ?6)",
                rusqlite::params![id, title, custom, cwd, at, deleted],
            )
            .unwrap();
        }
    }

    fn write_qoder_db(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE chat_sessions (
                session_id TEXT PRIMARY KEY, title TEXT, cwd TEXT, archived INTEGER,
                deleted_at INTEGER, created_at INTEGER, updated_at INTEGER
            );",
        )
        .unwrap();
        for (id, title, archived, deleted, at) in [
            ("archived", "归档的", 1, None, 400),
            ("deleted", "删除的", 0, Some(350), 350),
            ("old", "旧的", 0, None, 100),
            ("new", "新的", 0, None, 300),
        ] {
            conn.execute(
                "INSERT INTO chat_sessions
                    (session_id, title, cwd, archived, deleted_at, created_at, updated_at)
                 VALUES (?1, ?2, '/w/q', ?3, ?4, ?5, ?5)",
                rusqlite::params![id, title, archived, deleted, at],
            )
            .unwrap();
        }
    }

    #[test]
    fn workbuddy_本地库过滤删除并排序() {
        let dir = tmpdir("workbuddy-db");
        let path = dir.join("workbuddy.db");
        write_workbuddy_db(&path);
        let list = workbuddy_sessions_from_db(&path, "workbuddy").unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].title, "新的");
        assert_eq!(list[1].title, "自定义标题");
        assert_eq!(list[2].title, "旧的");
        assert!(list.iter().all(|s| s.state == "unknown"));
        assert_eq!(list[0].source, "workbuddy");
        assert_eq!(list[0].agent, "WorkBuddy");
        assert_eq!(list[0].id, "workbuddy:new");
    }

    #[test]
    fn qoder_本地库过滤归档与删除并排序() {
        let dir = tmpdir("qoder-db");
        let path = dir.join("main.sqlite");
        write_qoder_db(&path);
        let list = qoder_sessions_from_db(&path).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title, "新的");
        assert_eq!(list[1].title, "旧的");
        assert!(list.iter().all(|s| s.state == "unknown"));
        assert_eq!(list[0].source, "qoder");
        assert_eq!(list[0].id, "qoder:new");
    }

    #[test]
    fn 本地会话来源都在应用目录且标记为有会话() {
        for source in LOCAL_SESSION_SOURCES {
            let app = agent_app(source).unwrap_or_else(|| panic!("缺少来源 {source}"));
            assert!(app.session, "{source} 必须标记 session=true");
        }
    }

    #[test]
    fn dsh_回合开着是运行中_停久了降成未知() {
        let now = 10_000_000u64;
        let open = json!({"record":{"rows":{"turnBoundary":{"val":{"openTurnStartSeq":12,"lastTurn":1}}}}});
        assert_eq!(dsh_state(&open, now - 60_000, now).0, "working");
        assert_eq!(
            dsh_state(&open, now - DSH_WORKING_STALE_MS - 1, now).0,
            "unknown",
            "没有新写入就不能继续报运行中"
        );
    }

    #[test]
    fn dsh_回合结束后刚完成是_done_旧了就只是空闲() {
        let now = 10_000_000u64;
        let closed = json!({"record":{"rows":{"turnBoundary":{"val":{"openTurnStartSeq":null,"lastTurn":3}}}}});
        assert_eq!(dsh_state(&closed, now - 60_000, now).0, "done");
        assert_eq!(
            dsh_state(&closed, now - DSH_DONE_FRESH_MS - 1, now).0,
            "idle",
            "很久以前的回合不能一直显示完成"
        );
    }

    #[test]
    fn dsh_有待回答的问题就是等你() {
        let now = 10_000_000u64;
        let q = json!({"record":{"rows":{
            "userQuestions":{"val":{"questions":{"active":[{"id":1},{"id":2}]}}},
            "turnBoundary":{"val":{"openTurnStartSeq":7,"lastTurn":1}}
        }}});
        let (state, detail) = dsh_state(&q, now, now);
        assert_eq!(state, "waiting");
        assert!(detail.unwrap_or_default().contains("问题"));
    }

    #[test]
    fn dsh_没有回合信息时是未知_不是完成() {
        let now = 10_000_000u64;
        let (state, _) = dsh_state(&json!({"record":{"rows":{}}}), now, now);
        assert_eq!(state, "unknown");
        assert_ne!(state, "done");

        // 字段被改名 / 没写全、只剩 lastTurn：也不能拿 lastTurn 猜成完成
        let renamed = json!({"record":{"rows":{"turnBoundary":{"val":{"lastTurn":5}}}}});
        let (state2, detail) = dsh_state(&renamed, now, now);
        assert_eq!(state2, "unknown");
        assert!(detail.unwrap_or_default().contains("回合信息"));
    }

    #[test]
    fn dsh_标题去掉代码围栏_取第一行正文() {
        let v = json!({"record":{"rows":{"titleInput":{"val":{
            "text":"```text\n请修一下登录\n第二行内容"
        }}}}});
        assert_eq!(dsh_title(&v), "请修一下登录");
        // DSH 自己起的标题优先
        let v2 = json!({"record":{"rows":{
            "title":{"val":"修登录"},
            "titleInput":{"val":{"text":"第一行提示词"}}
        }}});
        assert_eq!(dsh_title(&v2), "修登录");
    }

    #[test]
    fn dsh_会话文件能读成会话行() {
        let root = tmpdir("dsh-cache");
        write_dsh_session(
            &root,
            "11111111-1111-1111-1111-111111111111",
            json!({"record":{
                "identity":{"cwd":"C:/work/app"},
                "rows":{
                    "title":{"val":"修一下登录"},
                    "turnBoundary":{"val":{"openTurnStartSeq":5,"lastTurn":1}}
                }
            }}),
        );
        let list = dsh_sessions_in(&root, now_ms());
        assert_eq!(list.len(), 1);
        let s = &list[0];
        assert_eq!(s.source, DSH_SOURCE);
        assert_eq!(s.agent, "DSH");
        assert_eq!(s.id, "dsh:11111111-1111-1111-1111-111111111111");
        assert_eq!(s.title, "修一下登录");
        assert_eq!(s.cwd, "C:/work/app");
        assert_eq!(s.state, "working");
        assert!(s.updated_at > 0);
    }

    #[test]
    fn dsh_排序用宿主列表的更新时间_不用文件_mtime() {
        let root = tmpdir("dsh-order");
        let now = now_ms();
        let base = now - 60_000;
        write_dsh_session(
            &root,
            "older-but-recently-active",
            json!({"record":{
                "identity":{"cwd":"/w/a","createdAt": base - 5_000},
                "rows":{
                    "title":{"val":"后活跃"},
                    "sessionListMetadata":{"val":{"lastPromptAt": base - 1_000}},
                    "timeContext":{"val":{"lastMessageTime": base + 4_000}},
                    "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}}
                }
            }}),
        );
        write_dsh_session(
            &root,
            "newer-created",
            json!({"record":{
                "identity":{"cwd":"/w/b","createdAt": base - 2_000},
                "rows":{
                    "title":{"val":"先建"},
                    "sessionListMetadata":{"val":{"lastPromptAt": base - 3_000}},
                    "timeContext":{"val":{"lastMessageTime": base - 2_000}},
                    "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}}
                }
            }}),
        );
        let list = dsh_sessions_in(&root, now);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title, "后活跃", "宿主按更新时间把最近活跃的排前面");
        assert_eq!(list[1].title, "先建");
        assert_eq!(list[0].updated_at, base + 4_000);
    }

    #[test]
    fn dsh_坏文件只跳过自己() {
        let root = tmpdir("dsh-bad");
        write_dsh_session(
            &root,
            "good",
            json!({"record":{"identity":{"cwd":"/w/a"},"rows":{
                "title":{"val":"好的会话"},
                "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}}
            }}}),
        );
        let dir = dsh_cache_dir(&root);
        fs::write(dir.join("bad.json"), "{ 不是 json").unwrap();
        let list = dsh_sessions_in(&root, now_ms());
        assert_eq!(list.len(), 1, "坏文件不能把别的会话一起弄没");
        assert_eq!(list[0].title, "好的会话");
    }

    #[test]
    fn dsh_不显示已归档会话() {
        let root = tmpdir("dsh-archive");
        let now = now_ms();
        for (stem, title) in [("archived", "归档的"), ("kept", "保留的")] {
            write_dsh_session(
                &root,
                stem,
                json!({"record":{"identity":{"cwd":"/w/a"},"rows":{
                    "title":{"val":title},
                    "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}}
                }}}),
            );
        }
        fs::create_dir_all(root.join("storages")).unwrap();
        fs::write(
            root.join("storages").join("workspace.json"),
            json!({"global":{"archivedSessionIds":["archived"]}}).to_string(),
        )
        .unwrap();
        let list = dsh_sessions_in(&root, now);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "保留的");
    }

    #[test]
    fn dsh_不显示子agent但保留orca会话() {
        let root = tmpdir("dsh-subagent");
        let now = now_ms();
        for (stem, title, subagent) in [
            ("session-root", "根会话", false),
            ("child", "子会话", true),
            ("22222222-2222-2222-2222-222222222222", "Orca 会话", false),
        ] {
            let mut rows = json!({"title":{"val":title}});
            if subagent {
                rows["subagent"] =
                    json!({"val":{"identity":{"mode":"continuable","label":"子任务"}}});
            }
            write_dsh_session(
                &root,
                stem,
                json!({"record":{"identity":{"cwd":"/w/a"},"rows":rows}}),
            );
        }
        let list = dsh_sessions_in(&root, now);
        let titles: Vec<&str> = list.iter().map(|s| s.title.as_str()).collect();
        assert!(titles.contains(&"根会话"));
        assert!(titles.contains(&"Orca 会话"));
        assert!(!titles.contains(&"子会话"), "子 Agent 会话不能占满面板");
    }

    #[test]
    fn dsh_最多显示50条() {
        let root = tmpdir("dsh-limit");
        let now = now_ms();
        for i in 0..55 {
            write_dsh_session(
                &root,
                &format!("s{i:02}"),
                json!({"record":{"identity":{"cwd":"/w/a","createdAt":now - i * 1000},"rows":{
                    "title":{"val":format!("会话 {i}")},
                    "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}}
                }}}),
            );
        }
        let list = finalize_sessions(dsh_sessions_in(&root, now));
        assert_eq!(list.len(), SESSION_LIMIT);
    }

    #[test]
    fn 待办集合不受展示上限影响() {
        let sessions: Vec<AgentSession> = (0..60)
            .map(|i| AgentSession {
                id: format!("codex:{i}"),
                source: "codex".to_string(),
                agent: "Codex".to_string(),
                session_id: i.to_string(),
                title: format!("会话 {i}"),
                cwd: String::new(),
                state: if i == 59 { "waiting" } else { "working" }.to_string(),
                updated_at: (60 - i) as u64,
                detail: None,
                history: false,
            })
            .collect();
        let todo = waiting_sessions(&sessions);
        assert_eq!(todo.len(), 1, "待办集合不按来源截断");
        let shown = finalize_sessions(sessions);
        assert_eq!(shown.len(), SESSION_LIMIT);
        assert!(
            shown.iter().all(|session| session.state != "waiting"),
            "展示上限可以截掉最旧的 waiting，但待办必须保留它"
        );
    }

    #[test]
    fn dsh_进程探测不可用时按近期会话兜底() {
        let root = tmpdir("dsh-running");
        let now = now_ms();
        assert!(!dsh_running_in(&root, now));
        write_dsh_session(
            &root,
            "recent",
            json!({"record":{"identity":{"cwd":"/w/a"},"rows":{
                "title":{"val":"CLI 会话"},
                "turnBoundary":{"val":{"openTurnStartSeq":1,"lastTurn":1}}
            }}}),
        );
        assert!(dsh_running_in(&root, now), "没有进程探测时靠近期会话兜底");
        assert!(
            !dsh_running_in(&root, now + DSH_RECENT_MS + 60_000),
            "超过 12 小时的历史会话不能继续兜底"
        );
    }

    // ------------------------------------------------------------------
    // hook 路径陈旧
    // ------------------------------------------------------------------

    #[test]
    fn 能从_hook_命令里取出可执行文件路径() {
        assert_eq!(
            command_exe("\"C:\\old\\soul-float.exe\" --agents-event claude Stop"),
            "C:\\old\\soul-float.exe"
        );
        assert_eq!(
            command_exe("'/Applications/SoulFloat.app/Contents/MacOS/soul-float' --agents-event claude Stop"),
            "/Applications/SoulFloat.app/Contents/MacOS/soul-float"
        );
        assert_eq!(command_exe(""), "");
    }

    #[test]
    fn hook_指向的文件不存在才算坏() {
        let dir = tmpdir("hook-exists");
        let exe = dir.join("soul-float.exe");
        fs::write(&exe, "x").unwrap();
        assert!(!hook_binary_missing(&hook_command(&exe, "claude", "Stop")));

        // 换构建目录但文件还在：不算坏，旧副本写的事件仍落到同一个状态目录
        let other = dir.join("other.exe");
        fs::write(&other, "x").unwrap();
        assert!(!hook_binary_missing(&hook_command(
            &other, "claude", "Stop"
        )));

        // 文件被删 / 命令为空：事件永远到不了，必须报坏
        assert!(hook_binary_missing(
            "\"C:\\no\\such\\dir\\soul-float.exe\" --agents-event claude Stop"
        ));
        assert!(hook_binary_missing(""));
    }

    #[test]
    fn 只统计自己那一组_hook() {
        let root = json!({"hooks":{
            "Stop":[
                {"hooks":[{"command":"someone-else --whatever","type":"command"}]},
                {"hooks":[{"command":"\"C:\\\\old\\\\x.exe\" --agents-event claude Stop","type":"command"}]}
            ],
            "UserPromptSubmit":[
                {"hooks":[{"command":"\"C:\\\\old\\\\x.exe\" --agents-event claude UserPromptSubmit","type":"command"}]}
            ]
        }});
        let cmds = our_commands(&root, "claude");
        assert_eq!(cmds.len(), 2);
        assert!(cmds.iter().all(|c| c.contains("--agents-event")));
    }

    // ------------------------------------------------------------------
    // 接契约：下面是固化当前行为的快照。改 Agent 目录 / 来源 / 事件 / 字段时，
    // 必须连 docs/agents-contract.md 一起改，不能悄悄改掉。
    // ------------------------------------------------------------------

    #[test]
    fn agent_目录快照锁住十三个来源() {
        let actual: Vec<Value> = AGENT_APPS
            .iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "name": a.name,
                    "session": a.session,
                    "exe": a.exe,
                    "pathHints": a.path_hints,
                    "macNames": a.mac_names,
                })
            })
            .collect();

        let expected = json!([
            {"id":"codex","name":"Codex","session":true,"exe":["chatgpt.exe","codex.exe"],"pathHints":["openai.codex_","\\codex\\"],"macNames":["Codex"]},
            {"id":"claude","name":"Claude Code","session":true,"exe":["claude.exe"],"pathHints":["\\claude\\","claude_","anthropic.claude_"],"macNames":["Claude"]},
            {"id":"dsh","name":"DSH","session":true,"exe":["deepseek harness.exe"],"pathHints":["\\deepseek harness\\"],"macNames":["DeepSeek Harness"]},
            {"id":"workbuddy","name":"WorkBuddy","session":true,"exe":["workbuddy.exe","workbuddy-app.exe"],"pathHints":["\\workbuddy\\"],"macNames":["WorkBuddy"]},
            {"id":"workbuddy-ai","name":"WorkBuddy AI","session":true,"exe":["workbuddyai.exe","workbuddyai-app.exe"],"pathHints":["\\workbuddyai\\"],"macNames":["WorkBuddy AI","WorkBuddyAI"]},
            {"id":"qoder","name":"Qoder","session":true,"exe":["qoder.exe","qoder cn.exe","qoder ide.exe"],"pathHints":["\\qoder\\","\\qoder cn\\"],"macNames":["Qoder","Qoder CN"]},
            {"id":"trae","name":"Trae","session":false,"exe":["trae.exe","trae cn.exe"],"pathHints":["\\trae\\","\\trae cn\\"],"macNames":["Trae","Trae CN"]},
            {"id":"opencode","name":"OpenCode","session":false,"exe":["opencode.exe"],"pathHints":["\\opencode\\","ai.opencode.desktop"],"macNames":["OpenCode"]},
            {"id":"deepai","name":"DeepAI Code","session":false,"exe":["deepai code.exe"],"pathHints":["\\deepai-code-desktop\\","\\deepai code\\"],"macNames":["DeepAI Code"]},
            {"id":"doubao","name":"豆包","session":false,"exe":["doubao.exe","doubaoapp.exe"],"pathHints":["\\doubao\\","\\豆包\\"],"macNames":["Doubao","豆包"]},
            {"id":"qianwen","name":"千问","session":false,"exe":["qianwen.exe","qwen.exe"],"pathHints":["\\qianwen\\","\\qwen\\","\\tongyi","\\千问\\"],"macNames":["Qianwen","千问","Qwen"]},
            {"id":"kimi","name":"Kimi","session":false,"exe":["kimi.exe"],"pathHints":["\\kimi\\"],"macNames":["Kimi"]},
            {"id":"windsurf","name":"Windsurf","session":false,"exe":["windsurf.exe"],"pathHints":["\\windsurf\\"],"macNames":["Windsurf"]},
        ]);
        assert_eq!(Value::Array(actual), expected, "Agent 目录变了，先确认契约");
    }

    #[test]
    fn 来源能力矩阵快照() {
        assert_eq!(SOURCES, ["claude", "codex"]);
        assert_eq!(
            LOCAL_SESSION_SOURCES,
            ["dsh", "workbuddy", "workbuddy-ai", "qoder"]
        );

        let sessions: Vec<&str> = AGENT_APPS
            .iter()
            .filter(|a| a.session)
            .map(|a| a.id)
            .collect();
        assert_eq!(
            sessions,
            [
                "codex",
                "claude",
                "dsh",
                "workbuddy",
                "workbuddy-ai",
                "qoder"
            ]
        );

        let windows: Vec<&str> = AGENT_APPS
            .iter()
            .filter(|a| !a.session)
            .map(|a| a.id)
            .collect();
        assert_eq!(
            windows,
            ["trae", "opencode", "deepai", "doubao", "qianwen", "kimi", "windsurf"]
        );

        for meta in catalog_meta() {
            assert_eq!(
                meta.local_sessions,
                LOCAL_SESSION_SOURCES.contains(&meta.id.as_str()),
                "{} 的 localSessions 标记",
                meta.id
            );
            assert_eq!(
                meta.session,
                SOURCES.contains(&meta.id.as_str())
                    || LOCAL_SESSION_SOURCES.contains(&meta.id.as_str()),
                "{} 的 session 标记",
                meta.id
            );
        }
    }

    #[test]
    fn hook_来源和事件列表快照() {
        assert_eq!(
            CLAUDE_EVENTS,
            [
                "SessionStart",
                "UserPromptSubmit",
                "PermissionRequest",
                "Stop",
                "Interrupt",
                "StopFailure",
                "SessionEnd"
            ]
        );
        assert_eq!(
            CODEX_EVENTS,
            [
                "SessionStart",
                "UserPromptSubmit",
                "PermissionRequest",
                "Stop",
                "Interrupt"
            ]
        );
        assert_eq!(events_for("claude").unwrap(), CLAUDE_EVENTS.as_slice());
        assert_eq!(events_for("codex").unwrap(), CODEX_EVENTS.as_slice());
        let err = events_for("gemini").unwrap_err();
        assert!(err.contains("未知来源"), "{err}");
    }

    fn assert_keys(value: &Value, expected: &[&str]) {
        let object = value.as_object().expect("必须是 JSON 对象");
        let mut actual: Vec<&str> = object.keys().map(String::as_str).collect();
        actual.sort_unstable();
        let mut wanted = expected.to_vec();
        wanted.sort_unstable();
        assert_eq!(actual, wanted, "JSON 字段名变了：{value}");
    }

    #[test]
    fn 会话与状态_json_字段快照() {
        let session = AgentSession {
            id: "claude:1".into(),
            source: "claude".into(),
            agent: "Claude Code".into(),
            session_id: "1".into(),
            title: "做一件事".into(),
            cwd: "/work".into(),
            state: "working".into(),
            updated_at: 123,
            detail: Some("等待批准".into()),
            history: false,
        };
        let value = serde_json::to_value(&session).unwrap();
        assert_keys(
            &value,
            &[
                "id",
                "source",
                "agent",
                "sessionId",
                "title",
                "cwd",
                "state",
                "updatedAt",
                "detail",
            ],
        );
        assert_eq!(value["sessionId"], "1");
        assert_eq!(value["updatedAt"], 123);
        assert!(value.get("history").is_none(), "非历史会话不输出 history");

        let from_history = AgentSession {
            history: true,
            ..session.clone()
        };
        let value = serde_json::to_value(&from_history).unwrap();
        assert_eq!(value["history"], true);
        assert_keys(
            &value,
            &[
                "id",
                "source",
                "agent",
                "sessionId",
                "title",
                "cwd",
                "state",
                "updatedAt",
                "detail",
                "history",
            ],
        );

        let without_detail = AgentSession {
            detail: None,
            ..session.clone()
        };
        let value = serde_json::to_value(&without_detail).unwrap();
        assert!(value.get("detail").is_none(), "detail 为空时必须省略");

        let file = AgentsFile {
            schema_version: SCHEMA_VERSION,
            updated_at: 9,
            sessions: vec![session],
        };
        let value = serde_json::to_value(&file).unwrap();
        assert_keys(&value, &["schemaVersion", "updatedAt", "sessions"]);
        assert_eq!(value["schemaVersion"], SCHEMA_VERSION);

        let installed = InstalledSource {
            source: "claude".into(),
            config_path: "/tmp/settings.json".into(),
            exists: true,
            events: vec!["Stop".into()],
            stale: false,
            problem: Some("坏配置".into()),
        };
        let value = serde_json::to_value(&installed).unwrap();
        assert_keys(
            &value,
            &[
                "source",
                "configPath",
                "exists",
                "events",
                "stale",
                "problem",
            ],
        );
        let without_problem = InstalledSource {
            problem: None,
            ..installed
        };
        let value = serde_json::to_value(&without_problem).unwrap();
        assert!(value.get("problem").is_none(), "problem 为空时必须省略");

        let report = StatusReport {
            agents_path: "/tmp/agents.json".into(),
            events_dir: "/tmp/events".into(),
            pending_events: 0,
            file: AgentsFile::default(),
            installed: Vec::new(),
            disabled: false,
            off: true,
            state_dir: "/tmp".into(),
        };
        let value = serde_json::to_value(&report).unwrap();
        assert_keys(
            &value,
            &[
                "agentsPath",
                "eventsDir",
                "pendingEvents",
                "file",
                "installed",
                "disabled",
                "off",
                "stateDir",
            ],
        );

        let view = AgentsView {
            schema_version: SCHEMA_VERSION,
            updated_at: 0,
            path: "/tmp/agents.json".into(),
            state_dir: "/tmp".into(),
            sessions: Vec::new(),
            todo_sessions: Vec::new(),
            installed: Vec::new(),
            disabled: false,
            store_available: BTreeMap::new(),
        };
        let value = serde_json::to_value(&view).unwrap();
        assert_keys(
            &value,
            &[
                "schemaVersion",
                "updatedAt",
                "path",
                "stateDir",
                "sessions",
                "todoSessions",
                "installed",
                "disabled",
                "storeAvailable",
            ],
        );
    }

    #[test]
    fn workbuddy_ai_用自己的名称和_id_前缀() {
        let dir = tmpdir("workbuddy-ai-db");
        let path = dir.join("workbuddy.db");
        write_workbuddy_db(&path);
        let list = workbuddy_sessions_from_db(&path, "workbuddy-ai").unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].source, "workbuddy-ai");
        assert_eq!(list[0].agent, "WorkBuddy AI");
        assert_eq!(list[0].id, "workbuddy-ai:new");
    }

    #[test]
    fn dsh_真实缓存包装_version_record_也能读() {
        let raw = json!({
            "version": 1,
            "record": {
                "identity": { "cwd": "/work", "createdAt": 1000 },
                "rows": {
                    "title": { "val": "真实标题" },
                    "turnBoundary": { "val": { "openTurnStartSeq": 5, "lastTurn": 0 } },
                    "sessionListMetadata": { "val": { "lastPromptAt": 2000 } }
                }
            }
        });
        let parsed = dsh_parse(&raw);
        assert_eq!(parsed.title, "真实标题");
        assert_eq!(parsed.cwd, "/work");
        let (state, detail) = dsh_state_raw(&parsed, 2000, 3000);
        assert_eq!(state, "working");
        assert!(detail.is_none());
    }

    fn write_codex_history_db(path: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY, name TEXT, title TEXT, cwd TEXT, updated_at INTEGER,
                updated_at_ms INTEGER, archived INTEGER, thread_source TEXT
            );",
        )
        .unwrap();
        for (id, name, title, cwd, at_ms, archived, kind) in [
            (
                "new",
                Some("新标题"),
                "first prompt",
                "/w/new",
                200_500i64,
                0,
                "user",
            ),
            ("legacy", None, "旧标题", "/w/legacy", 150_500, 0, ""),
            ("empty", None, "", "/w/empty", 100_500, 0, "user"),
            ("archived", Some("归档"), "x", "/w/a", 300_500, 1, "user"),
            (
                "subagent",
                Some("子代理"),
                "x",
                "/w/s",
                400_500,
                0,
                "subagent",
            ),
            ("voice", None, "语音", "/w/v", 500_500, 0, "voice_chat"),
        ] {
            conn.execute(
                "INSERT INTO threads
                    (id, name, title, cwd, updated_at, updated_at_ms, archived, thread_source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![id, name, title, cwd, at_ms / 1000, at_ms, archived, kind],
            )
            .unwrap();
        }
    }

    #[test]
    fn codex_历史会话过滤归档与子代理() {
        let dir = tmpdir("codex-history");
        let path = dir.join("state_5.sqlite");
        write_codex_history_db(&path);
        let list = codex_history_sessions_from_db(&path).unwrap();
        let titles: Vec<&str> = list.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["新标题", "旧标题", "empty"]);
        assert_eq!(list[0].id, "codex:new");
        assert_eq!(list[0].agent, "Codex");
        assert_eq!(list[0].updated_at, 200_500);
        assert!(list.iter().all(|s| s.state == "unknown" && s.history));
        assert!(list.iter().all(|s| s.detail.is_none()));
    }

    #[test]
    fn codex_有多份_state_库时优先版本最大的() {
        let dir = tmpdir("codex-state-pick");
        for name in [
            "state_4.sqlite",
            "state_12.sqlite",
            "state_x.sqlite",
            "other.sqlite",
        ] {
            fs::write(dir.join(name), b"").unwrap();
        }
        assert_eq!(
            codex_state_db_paths_in(&dir),
            vec![dir.join("state_12.sqlite"), dir.join("state_4.sqlite")]
        );
    }

    fn write_claude_history_jsonl(path: &Path, lines: &[Value]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let text = lines
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(path, text).unwrap();
    }

    fn set_mtime_ms(path: &Path, ms: u64) {
        // Windows 上 File::open 只有读权限，set_modified 会 PermissionDenied；用写句柄。
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    }

    #[test]
    fn clean_during_poll_discards_history_and_skips_remaining_reads() {
        let cleaned = std::cell::Cell::new(false);
        let result = read_history_while_enabled(
            || cleaned.get(),
            || {
                cleaned.set(true);
                Vec::new()
            },
            || panic!("清理后不能继续读取 Claude"),
        );
        assert!(result.is_none());
        assert!(read_history_while_enabled(
            || cleaned.get(),
            || panic!("清理后不能开始读取 Codex"),
            || panic!("清理后不能开始读取 Claude"),
        )
        .is_none());
    }

    #[test]
    fn claude_无效历史不生成会话且坏行不影响后续记录() {
        let path = tmpdir("claude-invalid").join("broken.jsonl");
        fs::write(&path, "not json\n{}\nnull\n").unwrap();
        assert!(claude_history_from_file(&path).unwrap().is_empty());
        fs::write(&path, [0xff]).unwrap();
        assert!(claude_history_from_file(&path).is_err());
        let record = json!({"type":"user","message":{"content":"有效提示"}});
        fs::write(&path, format!("not json\n{record}")).unwrap();
        assert_eq!(
            claude_history_from_file(&path).unwrap()[0].title,
            "有效提示"
        );
        let prefix = "\n".repeat(CLAUDE_HISTORY_LINES);
        fs::write(&path, format!("{prefix}{record}")).unwrap();
        assert!(claude_history_from_file(&path).unwrap().is_empty());
    }

    #[test]
    fn claude_历史会话读标题_cwd_并跳过子代理() {
        let root = tmpdir("claude-history");
        let projects = root.join("projects");
        let session_dir = projects.join("-work-demo");
        let summary = session_dir.join("aaa.jsonl");
        let prompt = session_dir.join("bbb.jsonl");
        let array = session_dir.join("ccc.jsonl");
        let bad = session_dir.join("bad.jsonl");
        let legacy_subagent = session_dir.join("agent-legacy.jsonl");
        write_claude_history_jsonl(
            &summary,
            &[
                json!({"type":"summary","summary":"总结标题"}),
                json!({"type":"user","cwd":"/work/demo","message":{"role":"user","content":"原始提示"}}),
            ],
        );
        write_claude_history_jsonl(
            &prompt,
            &[
                Value::String("not json".into()),
                json!({"type":"user","isSidechain":true,"cwd":"/work/prompt","message":{"role":"user","content":"旁路提示"}}),
                json!({"type":"user","cwd":"/work/prompt","message":{"role":"user","content":"帮我修登录"}}),
            ],
        );
        write_claude_history_jsonl(
            &array,
            &[
                json!({"type":"user","cwd":"/work/arr","message":{"role":"user","content":[
                    {"type":"tool_result","content":"ignored"},
                    {"type":"text","text":"<system-reminder>别拿这个当标题</system-reminder>"},
                    {"type":"text","text":"数组标题"}
                ]}}),
            ],
        );
        write_claude_history_jsonl(
            &bad,
            &[
                json!({"type":"user","isMeta":true,"cwd":"/work/meta","message":{"content":"隐藏提示"}}),
            ],
        );
        write_claude_history_jsonl(
            &session_dir.join("subagents").join("agent-x.jsonl"),
            &[json!({"type":"user","message":{"content":"子代理"},"cwd":"/work/sub"})],
        );
        write_claude_history_jsonl(
            &legacy_subagent,
            &[json!({"type":"user","message":{"content":"旧版子代理"},"cwd":"/work/legacy-sub"})],
        );
        set_mtime_ms(&summary, 1_000_500);
        set_mtime_ms(&prompt, 1_000_400);
        set_mtime_ms(&array, 1_000_300);
        set_mtime_ms(&bad, 1_000_200);

        let list = claude_history_sessions_in(&projects);
        assert_eq!(list.len(), 4, "子代理目录里的会话不列");
        let titles: Vec<&str> = list.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["总结标题", "帮我修登录", "数组标题", "meta"]);
        assert_eq!(list[0].cwd, "/work/demo");
        assert_eq!(list[0].id, "claude:aaa");
        assert_eq!(list[0].agent, "Claude Code");
        assert_eq!(list[0].updated_at, 1_000_500);
        assert!(list.iter().all(|s| s.state == "unknown" && s.history));
    }

    #[test]
    fn hook_会话优先于同_id_的历史会话() {
        let hook = AgentSession {
            id: "codex:same".into(),
            source: "codex".into(),
            agent: "Codex".into(),
            session_id: "same".into(),
            title: "实时标题".into(),
            cwd: "/w".into(),
            state: "working".into(),
            updated_at: 10,
            detail: None,
            history: false,
        };
        let history = AgentSession {
            id: "codex:same".into(),
            title: "历史标题".into(),
            state: "unknown".into(),
            history: true,
            ..hook.clone()
        };
        let merged = merge_sessions(vec![hook.clone()], vec![history]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].state, "working");
        assert_eq!(merged[0].title, "实时标题");
        assert!(!merged[0].history);
    }
}
