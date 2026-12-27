# Agents 接入契约（当前行为基线）

> 日期：2026-12-21。状态：**冻结**。后续接入 GitHub 开源项目的适配器之前，先以本文件和 `agents.rs` 的快照测试为准。
>
> 行为事实源是 [`src-tauri/src/agents.rs`](../src-tauri/src/agents.rs)。本文件只描述现有行为，不引入新行为；新增或升级一个来源时，先改代码和测试，再回来改这里。

## 1. 范围

SoulFloat 只**观察**本机已经运行/安装的 Agent，不启动 Agent，不代理模型 API，不开监听端口。

来源分三档：

1. **hook 接入**：写宿主的 hook 配置，宿主在回合边界调用 `soul-float --agents-event`。
2. **只读会话库**：读宿主自己落盘的 JSON 缓存或 SQLite；不写宿主文件。
3. **仅窗口**：只识别进程/窗口，不提供会话状态。

## 2. Agent 目录（13 个，顺序即侧栏顺序）

`AGENT_APPS` 是唯一来源。Windows 识别用 `exe`（小写文件名）加 `path_hints`（小写安装路径片段）；macOS 用 `mac_names` 匹配应用名。

| id | 名称 | Windows exe | Windows 路径片段 | macOS 应用名 | 会话档位 |
| --- | --- | --- | --- | --- | --- |
| `codex` | Codex | `chatgpt.exe`, `codex.exe` | `openai.codex_`, `\codex\` | Codex | hook |
| `claude` | Claude Code | `claude.exe` | `\claude\`, `claude_`, `anthropic.claude_` | Claude | hook |
| `dsh` | DSH | `deepseek harness.exe` | `\deepseek harness\` | DeepSeek Harness | 只读缓存 |
| `workbuddy` | WorkBuddy | `workbuddy.exe`, `workbuddy-app.exe` | `\workbuddy\` | WorkBuddy | 只读 SQLite |
| `workbuddy-ai` | WorkBuddy AI | `workbuddyai.exe`, `workbuddyai-app.exe` | `\workbuddyai\` | WorkBuddy AI, WorkBuddyAI | 只读 SQLite |
| `qoder` | Qoder | `qoder.exe`, `qoder cn.exe`, `qoder ide.exe` | `\qoder\`, `\qoder cn\` | Qoder, Qoder CN | 只读 SQLite |
| `trae` | Trae | `trae.exe`, `trae cn.exe` | `\trae\`, `\trae cn\` | Trae, Trae CN | 仅窗口 |
| `opencode` | OpenCode | `opencode.exe` | `\opencode\`, `ai.opencode.desktop` | OpenCode | 仅窗口 |
| `deepai` | DeepAI Code | `deepai code.exe` | `\deepai-code-desktop\`, `\deepai code\` | DeepAI Code | 仅窗口 |
| `doubao` | 豆包 | `doubao.exe`, `doubaoapp.exe` | `\doubao\`, `\豆包\` | Doubao, 豆包 | 仅窗口 |
| `qianwen` | 千问 | `qianwen.exe`, `qwen.exe` | `\qianwen\`, `\qwen\`, `\tongyi`, `\千问\` | Qianwen, 千问, Qwen | 仅窗口 |
| `kimi` | Kimi | `kimi.exe` | `\kimi\` | Kimi | 仅窗口 |
| `windsurf` | Windsurf | `windsurf.exe` | `\windsurf\` | Windsurf | 仅窗口 |

`catalog_meta()` 给前端额外返回 `session`（是否有会话来源）和 `localSessions`（是否是只读会话来源）。

## 3. 来源分层

| 集合 | 成员 | 含义 |
| --- | --- | --- |
| hook 来源 `SOURCES` | `claude`, `codex` | 会往宿主配置写回合边界/权限事件（Claude 7 个、Codex 5 个）；事件文件落盘后由 `--agents-poll` 收敛 |
| 只读会话来源 `LOCAL_SESSION_SOURCES` | `dsh`, `workbuddy`, `workbuddy-ai`, `qoder` | 只读宿主文件；不装 hook |
| 仅窗口 | 其余 7 个 | 只有进程/窗口识别和窗口切换 |

`session=true` 的来源恰好是上面 6 个；`localSessions=true` 的来源恰好是 4 个只读来源。hook 来源另有只读本地历史兜底（见 5.4a），不改变 `LOCAL_SESSION_SOURCES` / `localSessions`。

## 4. Hook 接入

### 4.1 配置位置

| 来源 | 配置路径 | 环境变量覆盖 |
| --- | --- | --- |
| `claude` | `~/.claude/settings.json` | `CLAUDE_CONFIG_DIR` |
| `codex` | `~/.codex/hooks.json` | `CODEX_HOME` |

`SOULFLOAT_STATE_DIR` 覆盖状态根目录；默认 Windows `%LOCALAPPDATA%\SoulFloat`，macOS `~/Library/Application Support/SoulFloat`，Linux `$XDG_STATE_HOME/SoulFloat` 或 `~/.local/state/SoulFloat`。

### 4.2 安装的事件

| 来源 | 事件（顺序固定） |
| --- | --- |
| `claude` | `SessionStart`, `UserPromptSubmit`, `PermissionRequest`, `Stop`, `Interrupt`, `StopFailure`, `SessionEnd` |
| `codex` | `SessionStart`, `UserPromptSubmit`, `PermissionRequest`, `Stop`, `Interrupt` |

刻意不装 `PreToolUse` / `PostToolUse` 等每次工具调用都会触发的事件。

### 4.3 写入格式与识别

每个事件写一个组：

```json
{
  "hooks": [
    {
      "hooks": [
        {
          "type": "command",
          "command": "\"<exe>\" --agents-event <source> <event>",
          "timeout": 10
        }
      ]
    }
  ]
}
```

- Windows 可执行文件路径用双引号，Unix 用单引号转义（`sh_quote`）。
- 识别自己的条目只看命令里有没有 `--agents-event`；清理旧路径也用同一标记。
- 安装幂等：先删掉该事件下所有自己的条目和空组，再追加当前一份；别人的组、别人的键原样保留。
- 配置不是合法 JSON、顶层不是对象、`hooks` 不是对象、某事件不是数组：**停止且不写盘**。
- 写入前备份 `<stem>.<毫秒>.<ext>.bak`，每个配置最多保留 10 份；临时文件 + rename 原子替换。
- 安装记录在 `<state>/install.json`：每个来源记录 `config`、`created`（配置文件是否由我们创建）、`backups`。

### 4.4 状态与清理

- 每个来源的 `InstalledSource` 包含 `source`、`configPath`、`exists`、`events`（只数自己的条目）、`stale`、可选 `problem`。
- 命令里的可执行文件不存在才算 `stale`；换了目录但文件还在不算坏。
- 卸载只删自己的 hook、空组、空事件；配置文件若由我们创建且顶层已空，则连文件一起删。
- `--agents-uninstall` 写 `agents.off`；`--agents-clean` 写 `agents.disabled`。存在任一个标记时 App 启动不自动安装；`--agents-install` 会清掉标记。
- 设置里的「安装 / 修复」「移除 hook」「彻底清理」走同一组函数。

## 5. 事件与状态机

### 5.1 事件文件

- 路径：`<state>/agents/events/<13 位毫秒>-<来源>-<事件名>-<pid 十六进制><进程内序号><纳秒低 12 位>.evt`。事件名只保留 ASCII 字母，空则写 `Unknown`；同毫秒仍冲突会重试。
- 前 13 位毫秒决定主顺序，同毫秒内按后缀排；读取按文件名解析时间，不依赖文件 mtime。
- 单个事件最多读 4 MiB；解析失败移到 `bad/`，最多留 20 份。
- 写入走临时文件 + rename，Unix 0600；接收器任何错误都退出 0，绝不阻塞宿主。
- 处理过的文件改名为 `.taken`，清理 60 秒前的 `.taken` / `.tmp` 残留。

### 5.2 事件 → 状态

| 事件 | 状态 | 说明 |
| --- | --- | --- |
| `SessionStart` | `idle` | 新建会话或回到空闲 |
| `UserPromptSubmit` | `working` | 标题取第一句提示词，截断 80 字 |
| `PreToolUse` / `PostToolUse` / `PostToolBatch` | `working` | keepalive；默认不安装，只用于已有事件回放 |
| `PermissionRequest` | `waiting` | 说明写「等待批准：<工具名>」或「等待批准」 |
| `Stop` | `done` | 回合结束 |
| `Interrupt` / `StopFailure` | `blocked` | 说明为「已中断」或「出错：…」 |
| 未识别事件 | 保持原状态 | 新会话落 `unknown`；绝不猜成 `done` |
| `SessionEnd` | 删除会话 | 从列表移除 |

- 同一会话同时存在 keepalive 与 `waiting` 时，keepalive 不覆盖 `waiting`。
- 新会话 `id = source:session_id`；缺少 `session_id` 时用 `anonymous` 并写明原因。
- 标题只认第一句提示词；没有提示词时用 cwd 的目录名，再没有用 Agent 名称。
- `working` 超过 30 分钟没有新事件降 `unknown`；`waiting` 不超时。
- 排序只看 `updatedAt` 降序，再按 `id`；状态只影响行样式，不参与排序。
- 每个来源展示最多 50 条；`todoSessions` 收集全部 `waiting`，不受 50 条截断。

### 5.3 DSH 只读缓存

- 根目录：`SOULFLOAT_DSH_DIR`，默认 `~/.dsh`；缓存目录 `storages/session_projcache/sessions/*.json`。
- 解析字段：标题（`record.rows.title.val` 或 `titleInput` 文本，去代码围栏取第一行正文）、cwd、待回答问题数、`rows.turnBoundary.val.openTurnStartSeq`、`lastTurn`、`identity.createdAt`、`lastPromptAt`、`lastMessageTime`、`rows.subagent.val.identity`。
- 过滤：`storages/workspace.json` 的 `global.archivedSessionIds`；`subagent.identity` 非空的子 Agent 不列。
- 状态：有待回答问题 → `waiting`；回合开着（`openTurnStartSeq` 是数字）且 30 分钟内 → `working`，否则 `unknown`；回合明确为 null 且 `lastTurn > 0`：10 分钟内 → `done`，否则 `idle`；没有回合字段 → `unknown`。
- 排序时间取 `createdAt` / `lastPromptAt` / `lastMessageTime` 的最大值；全缺才退回文件 mtime。
- 解析缓存按 path + mtime + size；超过 2048 条按 mtime 只留最新约 1024 条。
- 缺目录 → 空来源；单条坏文件跳过自己；读不到归档文件当没有归档。
- 进程探测可用时用它判断 DSH 是否在运行；探测不可用才退回「12 小时内有写入的会话」。

### 5.4 WorkBuddy / WorkBuddy AI / Qoder 只读 SQLite

- WorkBuddy：`~/.workbuddy/workbuddy.db`；WorkBuddy AI：`~/.workbuddy-ai/workbuddy.db`。表 `sessions`，`deleted_at IS NULL`；标题优先 `custom_title` 再 `title`；时间取 `last_activity_at` / `updated_at` / `created_at` 的最大可用值。
- Qoder：在应用数据根目录下依次找 `com.qoder.app.stable/main.sqlite`、`com.qodercn.app.stable/main.sqlite`、`Qoder/main.sqlite`、`Qoder CN/main.sqlite`。表 `chat_sessions`，过滤 `archived=0` 且 `deleted_at IS NULL`；时间取 `updated_at` / `created_at`。
- 三个来源最多各 50 条，按时间降序；状态统一 `unknown`（库中没有可靠的实时回合状态）。
- WorkBuddy / WorkBuddy AI / Qoder 的会话在界面不画状态点、不写「未知」，只在列表底部注明「本地会话库只读，没有实时状态。」（数据层仍是 `unknown`，不冒充其它状态）。
- 只读打开，`busy_timeout=200ms`；缓存按主库与 `-wal` 的 mtime + size；读取失败保留上一轮结果。
- 会话 id 前缀分别为 `workbuddy:`、`workbuddy-ai:`、`qoder:`；空标题显示「未命名会话」。

### 5.4a Claude / Codex 本地历史兜底

- 彻底清理后（存在 `agents.disabled`）不再读取或显示 Claude / Codex 历史，不删除宿主历史文件。重新安装后恢复。仅移除 hook（`agents.off`）仍显示只读历史。
- 只作 hook 的兜底：同一 id 在 `agents.json` 里已有 hook 会话时，以 hook 为准（hook 状态机与排序时间都不变）。历史会话 `state=unknown`、`history=true`，不计入待办。
- Codex：在 `$CODEX_HOME`（默认 `~/.codex`）找版本号最大的 `state_<n>.sqlite`，读 `threads` 表的 `id, name, title, cwd, updated_at_ms / updated_at`；`archived=0` 且 `thread_source` 为 `user` 或空（跳过子代理 / guardian / voice 等）；`name` 优先，其次 `title`（截断 80 字），空则用 cwd 目录名。
- Claude Code：在 `$CLAUDE_CONFIG_DIR`（默认 `~/.claude`）的 `projects/**/*.jsonl` 找历史，递归最多 3 层，跳过 `subagents/` 目录和 `agent-*.jsonl`（旧版子代理）；最多取最近修改的 100 个文件。标题优先 `type=summary` 的 `summary`，否则第一条非 `isMeta` / `isSidechain` 的 user 文本（逐块过滤以 `<` 开头的文本），再退回 cwd 目录名；只读每个文件前 200 行，跳过 JSON 语法错误的行，文本读取失败（含非法 UTF-8）或没有可识别会话记录的文件不列出；文件 mtime 作为 `updatedAt`。
- 只读：SQLite 只读打开（busy_timeout 200ms）；缓存按 path+mtime+size；读不到 / 格式变了就当空，不写宿主文件。历史来源与其它来源一样最多 50 条。
- JSON：`history` 为 true 时输出，false 时省略。界面对 `history=true` 的行不画状态点、不写「未知」，列表底部注明「含本地历史会话：只读，没有实时状态。」。

### 5.5 合并规则

- 完整会话表 = `agents.json` 中已落盘的 hook 会话 + 现场读到的 DSH / WorkBuddy / WorkBuddy AI / Qoder 会话 + Codex / Claude 本地历史会话。
- 同一个 id 以落盘数据为准；现场来源按 DSH、WorkBuddy、WorkBuddy AI、Qoder、Codex 历史、Claude 历史的顺序追加。
- 前端「待办」取合并后全部 `waiting`，不按展示上限截断；`storeAvailable` 标明只读库是否存在。

## 6. JSON 字段（序列化名）

- `AgentSession`：`id`, `source`, `agent`, `sessionId`, `title`, `cwd`, `state`, `updatedAt`, `detail`（无值时不输出）, `history`（仅历史会话输出 true）。
- `AgentsFile`：`schemaVersion`（当前 1）, `updatedAt`, `sessions`。
- `InstalledSource`：`source`, `configPath`, `exists`, `events`, `stale`, `problem`（无值时不输出）。
- `StatusReport`：`agentsPath`, `eventsDir`, `pendingEvents`, `file`, `installed`, `disabled`, `off`, `stateDir`。
- `AgentsView`：`schemaVersion`, `updatedAt`, `path`, `stateDir`, `sessions`, `todoSessions`, `installed`, `disabled`, `storeAvailable`。
- 六态：`waiting`, `working`, `blocked`, `done`, `idle`, `unknown`；界面文字见 README 的「会话状态」表。

## 7. 自动化保护

- `agents.rs` 的契约快照测试锁住：13 个 Agent 的全部识别字段、三档来源矩阵、两个 hook 来源的事件列表、JSON 字段名、DSH 真实 `{version, record}` 包装、WorkBuddy AI 名称/前缀。
- `npm run check` 除 L1–L6 外新增静态检查层：JSON 可解析、JS/MJS 语法、CSS 括号与变量定义、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`。
- 任何来源/事件/字段/路径变化，必须同时更新本文件和快照测试。目录、事件、字段的变化由快照测试直接拦住；文档与状态语义由 review 核对。

## 8. 明确不做

- 不启动、不托管、不内置 Agent；不代理模型请求。
- 不装 `PreToolUse` / `PostToolUse` 等高频 hook。
- 不把 `unknown` 显示成 `done`；只读库没有实时状态就保持 `unknown`。
- 不为 Trae、豆包、千问、Kimi、Windsurf、OpenCode、DeepAI Code 等仅窗口来源伪造会话状态。
- 不监听 TCP；hook 只写本地文件，MCP 走 stdio。
- 本次冻结不新增上游适配器；Qoder / OpenCode / Kimi / Windsurf 等升级另行设计。
