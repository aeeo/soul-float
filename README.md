# SoulFloat · 灵魂悬浮条

轻量级 Agent 切换工具与快捷侧边栏。查看 Codex 和 Claude Code 的进度，集中找出等你处理的会话。

**macOS 14+ · Windows** · [AGPL-3.0-only](LICENSE) · [灵魂软件工厂](https://soul.wamodel.com/)

[下载预览版](https://github.com/aeeo/soul-float/releases/latest) · [安装](#安装) · [在线体验](https://soul.wamodel.com/float/) · [提交需求](mailto:hearhear@foxmail.com)

[![SoulFloat 网页交互演示（示例数据）](docs/demo.gif)](https://soul.wamodel.com/float/)

*动图取自网页演示，使用示例数据。点击图片可以亲自试用。*

[![CI](https://github.com/aeeo/soul-float/actions/workflows/ci.yml/badge.svg)](https://github.com/aeeo/soul-float/actions/workflows/ci.yml)

<details>
<summary>查看设置面板与侧边栏截图</summary>

![SoulFloat 界面预览（示例数据）](docs/preview.png)

</details>

## 它能做什么

- **贴边条**：贴在主显示器右侧，高度按内容收紧并上下居中，内容放不下时铺满可用高度并纵向滚动。四档按键大小（电脑 40 / 48 / 56 / 64pt，触摸 56 / 64 / 72 / 80pt），电脑与触摸两种模式。
- **默认 8 个常用项**：退出应用、最小化、最大化、关闭窗口、复制、粘贴、截屏、锁屏。其余动作用「更多」或设置里的按钮库添加，共 83 个动作、9 个分类。
- **自定义**：快捷键、固定 App、网址、输入文字、运行脚本。点录入框直接按组合键，可起名、可固定到条上。
- **编辑**：右键动作（触摸模式长按）进入编辑，拖动排序、点减号移除，点加号打开按钮库。底部程序图标点击进入设置；右键条上空白处可切换自动隐藏、显示已安装 Agent、打开设置与编辑。
- **拖宽**：只有内容多到需要纵向滚动时，左侧中间才出现拖宽小条；按整列吸附到 1–5 列，松手才保存。多列时按钮按列从上到下、从右往左填充。
- **自动隐藏**：默认关闭。开启后不占系统工作区，鼠标移到右缘展开，触摸模式轻点边缘把手。
- **悬停提示**：显示完整名称或脚本内容，气泡宽度随内容收紧。macOS 的条是不抢焦点的面板，悬停靠全局鼠标监听，所以需要「辅助功能」权限。
- **深浅主题**：浅色、深色、跟随系统。
- **动效**：悬停高亮块跟随真实格子补间，提示气泡淡入淡出，面板与列表错开进场，设置里的标签与分段选择有滑动的选中块。可在设置里关掉；系统开启「减弱动态效果」时也会自动关闭（见下文）。
- **Agent 区**：条上按来源显示运行中的 Agent，悬停预览会话小窗；单击切换 Agent 本体窗口（在前台就最小化，否则切到前台或从最小化还原）。「Agent 待办」只汇总所有来源里「等你」的会话。
- **会话与窗口**：Agents 面板有会话、窗口两个签页。会话来自 Claude Code / Codex 的 hook、DSH 的只读缓存，以及 WorkBuddy / WorkBuddy AI / Qoder 的只读本地库；窗口列表来自系统窗口枚举，可在面板里切换 / 最小化 / 关闭。
- **Windows 任务栏接管（默认关闭）**：设置 → Agent →「接管任务栏」打开后，隐藏独立 Agent 窗口的任务栏按钮，代价是它们也会从 Alt+Tab 消失；关闭开关或退出应用即恢复。默认关闭时一切保持原样。
- **CLI 与 MCP**：同一套能力既能点，也能用命令和 MCP 工具（stdio）调用。

## 安装

### macOS：下载预览构建

到 [Releases](https://github.com/aeeo/soul-float/releases/latest) 下载最新的 universal 预览（`.zip` 或 `.dmg`，同时含 Apple Silicon 与 Intel 的二进制），解压 / 拖入「应用程序」。

这个预览构建**没有 Developer ID 签名，也没有公证**（只有 ad-hoc 签名）。首次打开会被 Gatekeeper 拦下：

1. 在 Finder 里右键 SoulFloat →「打开」，在弹窗里点「仍要打开」；或到「系统设置 → 隐私与安全性」底部点「仍要打开」。之后系统会记住你的选择。
2. 启动后按提示授予「辅助功能」权限：系统设置 → 隐私与安全性 → 辅助功能 → 打开 SoulFloat 的开关。
3. 因为签名身份是 ad-hoc，**更新版本后 macOS 可能认为它是另一个 App，需要重新允许并重新授权辅助功能**。如果授权开关是开的但动作仍报错，把 SoulFloat 从辅助功能列表里移除再重新添加。

要求 macOS 14 或更高版本。

### Windows：下载预览构建

到 [Releases](https://github.com/aeeo/soul-float/releases/latest) 下载 `SoulFloat-<版本>-windows-x64.zip`，解压后运行 `soul-float.exe`。需要 WebView2 Runtime（Windows 11 已内置；Windows 10 如缺失会弹窗提示并给出下载地址）。

exe 未签名，SmartScreen 可能提示「Windows 已保护你的电脑」；选择「更多信息 → 仍要运行」。

### 从源码构建

需要 Rust 1.88+、Node.js 24+（MCP 服务与校验脚本用）以及系统构建工具；macOS 还需 Xcode 命令行工具。

```bash
npm ci

# macOS：产出 build/SoulFloat.app（当前架构，ad-hoc 签名）
npm run build
open build/SoulFloat.app

# macOS：通用二进制（arm64 + x86_64）
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run build -- --universal
npm run app:install               # 可选：安装到 /Applications/SoulFloat.app 并启动

# Windows（在 PowerShell / cmd 中）：产出 src-tauri\target\release\soul-float.exe
npm run build
.\src-tauri\target\release\soul-float.exe
```

`npm run app:install -- --help` 列出安装参数（`--dest`、`--no-open`、`--dry-run`、`--authorize`）。`--authorize` 会重置辅助功能 / 屏幕录制授权，普通重装不要加。

打发布包：

```bash
npm run build -- --universal
npm run package                   # dist/ 下生成 universal .zip、.dmg 与 SHA256SUMS
```

打 `v*` 标签会触发 `.github/workflows/release.yml`：先在 Windows 和 macOS 跑完整校验，再构建并发布 macOS universal、Windows x64 预览与 `SHA256SUMS`。

## 权限

### 辅助功能（macOS，必需）

SoulFloat 需要「辅助功能」权限来做这些事：执行按键类动作、切换 / 最小化 / 关闭其他窗口、窗口避让、全局鼠标监听（悬停提示、点条外收起）。启动时 App 会向系统申请，系统弹出授权框时勾选 SoulFloat 即可。没有权限时，`--run` 等命令会明确返回错误，不会假装成功。

- 授予 / 修改：系统设置 → 隐私与安全性 → 辅助功能。
- 授权开关是开的但动作报错：把 SoulFloat 关掉再打开，或从列表里移除后重新添加。
- 更新后授权失效：ad-hoc 签名会随二进制变化；重新允许 App 并重新授权即可。

### 屏幕录制（可选）

窗口列表的标题来自系统窗口信息；没有「屏幕录制」权限时，标题可能为空，列表也可能不完整。核心动作不依赖它。

## 动效与「减弱动态效果」

系统开启「减弱动态效果」（macOS：辅助功能 → 显示 → 减弱动态效果；Windows：设置 → 辅助功能 → 视觉效果 → 动画效果）时，SoulFloat 会停用所有位移与淡入淡出，无论应用里的动效开关是什么状态。也可以在设置 → 通用 → 外观里把「动效」单独关掉：状态变化仍然保留，只是不再播放补间。悬停高亮块、提示气泡、Agents 面板、设置面板和列表进场都遵守同一个开关。

## Agent 接入

Agents 面板支持识别本机安装的 Claude Code、Codex、DSH、WorkBuddy、WorkBuddy AI、Qoder、Trae、OpenCode、DeepAI Code、豆包、千问、Kimi、Windsurf 等 Agent 的独立窗口。Claude Code / Codex 的会话状态通过 hook 采集；DSH 读只读会话缓存；WorkBuddy / WorkBuddy AI / Qoder 读只读本地会话库。没有会话来源的 Agent 只显示窗口，不虚构状态。Agent 图标只从本机应用包读取，缺失时显示应用名；仓库不打包任何 Agent 图标。

侧栏默认只显示正在运行的 Agent。右键侧栏空白处勾选「显示已安装的 Agent」后，已安装但未运行的也会列出来。设置 → Agent →「Agent 管理」列出支持项以及它们在本机的安装 / 运行状态。

### 会话状态

| 状态 | 含义 |
| --- | --- |
| 运行中 | 正在工作 |
| 等你 | 在申请工具权限或等待回答，需要你处理 |
| 被卡住 | 中断或失败，需要看一眼 |
| 完成 | 正常收尾（只在能证明回合刚结束时显示） |
| 空闲 | 会话开着但没在干活 |
| 未知 | 信息不足或已超时；**不会冒充完成** |

会话列表按来源自己的更新时间排序，状态只影响行的样式。WorkBuddy / WorkBuddy AI / Qoder 的本地库没有可靠的实时回合状态，固定显示「未知」，也不计入「等你」待办。DSH 的「等你」只认待回答的问题；读不懂的字段按运行中 / 未知处理。

### Hook 自动写入（Claude Code / Codex）

**第一次正常启动 App 时（之前没有卸载或清理过），会自动把 hook 写进两个宿主的配置文件**，不用手动安装：

- `~/.claude/settings.json`：在 `hooks` 里加入 `SessionStart`、`UserPromptSubmit`、`PermissionRequest`、`Stop`、`Interrupt`、`StopFailure`、`SessionEnd` 七个事件。
- `~/.codex/hooks.json`：加入 `SessionStart`、`UserPromptSubmit`、`PermissionRequest`、`Stop`、`Interrupt` 五个事件。

每个事件调用一次 `soul-float --agents-event <来源> <事件>`（记录的是安装当时可执行文件的绝对路径）。宿主发生事件时，CLI 把事件原子写入状态目录；App 每秒读取并更新会话状态。写入前会先备份原文件（同目录的 `settings.<毫秒>.json.bak` / `hooks.<毫秒>.json.bak`，最多保留 10 份）；只增删包含 `--agents-event` 的条目，文件里其他内容原样保留；遇到解析不了的坏文件会报错，一个字节都不改。如果配置文件原本不存在，会新建并在 `install.json` 里记下。

hook 装上不等于一直有效：状态里会核对命令中的可执行文件是否还存在。文件被删或目录清空后，Agents 面板会把「安装」改成「修复」并显示旧路径。

> 当前 13 个 Agent 的识别字段、三档来源、hook 事件、状态映射与 JSON 字段已冻结在 [docs/agents-contract.md](docs/agents-contract.md)。新增或升级来源时，同步改契约与快照测试。

**撤回方式**（任选其一）：

- 设置 → Agent →「Agents 接入」：点「移除 hook」只撤掉我们写入的条目（已采集的会话保留）；点「彻底清理…」两次确认后还会删除备份、`agents.json`、事件目录与安装记录。两者都会留下标记，App 下次启动不会再自动装回去。
- 命令行：`soul-float --agents-uninstall`（两个来源；只撤一个用 `--agents-uninstall claude` 或 `--agents-uninstall codex`）；`soul-float --agents-clean` 彻底清理全部来源的 hook、备份与采集数据。
- 手动：从两个配置文件里删掉命令包含 `--agents-event` 的 hook 条目，再删除状态目录里的 `agents.json`、`agents/`、`install.json`。手动删完条目后 App 下次启动会以为没装过而重新写入，所以要先运行 `soul-float --agents-uninstall`（它负责撤条目并写入 `agents.off` 标记，保留已采集数据），或手动在状态目录里创建 `agents.off`。

卸载或彻底清理之后想重新启用：运行 `soul-float --agents-install`（可带来源名），或在 Agents 面板 / 设置里点「安装 / 修复」。清除标记后又恢复「首次启动自动安装」。

`--agents-status` 查看接入状态，`--agents-sessions` 打印面板看到的完整会话列表。

多来源融合与能力分级的目标协议见 [`docs/agent-integration-protocol.md`](docs/agent-integration-protocol.md)，方案流程图见 [`docs/agent-integration-flow.md`](docs/agent-integration-flow.md)；它们不改变当前冻结契约，当前 13 家各用哪个来源、目标到哪一档、哪些能力还不能声明，都写在这两份文档里。

### Agent 支持地图（长期维护）

2026-12-21 预研后，agentsview 判定 **no-go**：对当前 13 家只有 OpenCode 是净新增；Qoder 换源会丢会话，WorkBuddy 也需额外过滤；而且不启后台服务时拿不到会话标题。它不再作为 L1 后端。**本表同时列出当前 13 家和其它主流 Agent，明确支持与不支持。**

**当前 13 家**

| Agent | 接入方式 | 等级 | 能看到 | 看不到 / 不支持的原因 |
| --- | --- | --- | --- | --- |
| Claude Code | hook（7 个事件） | L3 六态 | 会话列表、干活、等你、完成、被卡住 | — |
| Codex | hook（5 个事件） | L3 六态 | 会话列表、干活、等你、完成、被卡住 | 没有 `SessionEnd`，会话结束后的清理不完整 |
| DSH | 只读缓存 | L3 五态 | 会话列表、干活、等你、完成 | 没有“被卡住” |
| WorkBuddy | 本地 SQLite | L1 | 会话列表 / 历史 | 没有实时状态；agentsview 已否决 |
| WorkBuddy AI | 本地 SQLite | L1 | 会话列表 / 历史 | 没有实时状态；agentsview 未收录它 |
| Qoder | 本地 SQLite | L1 | 会话列表 / 历史 | 没有实时状态；agentsview 换源会丢会话 |
| Trae | 仅窗口 | L0 | 窗口识别 / 切换 | 会话数据不是可读的明文格式 |
| OpenCode | 仅窗口 | L0 | 窗口识别 / 切换 | agentsview 已否决；没有实时状态；要历史需另立单家只读适配 |
| DeepAI Code | 仅窗口 | L0 | 窗口识别 / 切换 | 没有可用会话来源 |
| 豆包 | 仅窗口 | L0 | 窗口识别 / 切换 | 没有可用会话来源 |
| 千问 | 仅窗口 | L0 | 窗口识别 / 切换 | 桌面版没有来源；Qwen Code 是另一个 CLI |
| Kimi | 仅窗口 | L0 | 窗口识别 / 切换 | 本机没有可用会话数据；Kimi Work 不是当前这个 Kimi |
| Windsurf | 仅窗口 | L0 | 窗口识别 / 切换 | 本机没有可用会话数据；agentsview 已否决 |

**其它主流 Agent（当前未接入）**

| Agent | 仍缺什么 / 现状 | 当前结论 |
| --- | --- | --- |
| Kimi Code | 有“开始 / 提交 / 权限 / 结束”事件；不在当前 13 家 | 暂不接；要接按 L3 五态、另立 id |
| Qwen Code | 同上 | 暂不接；要接按 L3 五态、另立 id |
| Copilot CLI | 有权限和结束；缺明确的中断 / 失败事件 | 暂不接；最多五态 |
| Devin CLI | 有权限和结束；缺明确的中断 / 失败事件 | 暂不接；最多五态 |
| Qoder CLI | Claude 风格 hook；和 Qoder 桌面不是同一个能力 | 暂不接；不能算桌面版 |
| Cline CLI | 有完成 / 失败事件，但没有权限请求 | 暂不接；缺“等你” |
| Gemini CLI | 没有权限请求和失败事件 | 不支持 L3；最多 L2 |
| Cursor | 没有权限请求和失败事件 | 不支持 L3；最多 L2 |
| Grok Build | 只有权限被拒，没有权限请求；没有失败事件 | 不支持 L3；最多 L2 |
| Antigravity | 只有工具和停止事件 | 最多 L2 |
| Aider | 没有生命周期 hook，只有历史 | 不支持 L3；最多做档案 / 窗口 |

事件名和版本会变，以各家当前 hooks 文档和 [Numbat 覆盖表](https://github.com/perplexityai/numbat/blob/main/docs/agent-coverage.md) 为准。新增或升级 Agent 时更新本表，接新事件时同步改协议、契约与测试；不要再用 agentsview 做统一档案源。

### 其它会话来源

- **DSH**：只读 `~/.dsh/storages/session_projcache/sessions/*.json`（归档会话已过滤，子 Agent 会话不列，按宿主更新时间最多显示 50 条）。没有独立桌面窗口时，按进程识别 DSH（Windows 看 `dsh.exe` / `DeepSeek Harness.exe`，macOS 用 `pgrep` 匹配 `@deepseek-ai/dsh`），探测不可用才退回近 12 小时的会话。可用 `SOULFLOAT_DSH_DIR` 指向其他 profile。
- **WorkBuddy / WorkBuddy AI / Qoder**：只读本地 SQLite 会话库（WorkBuddy 的 `workbuddy.db`、Qoder 的 `main.sqlite`），不写库。库被宿主占用或写坏时保留上一轮结果。没有可靠的实时状态，统一显示「未知」。
- **Trae**：暂只识别独立窗口，不采集会话（本机数据不是可读的明文库）。

## 数据路径

| 内容 | macOS | Windows |
| --- | --- | --- |
| 配置 | `~/Library/Application Support/soul-float/config.json` | `%APPDATA%\soul-float\config.json` |
| Agent 状态、会话数据、安装记录 | `~/Library/Application Support/SoulFloat/` | `%LOCALAPPDATA%\SoulFloat\` |
| Claude Code hook 配置 | `~/.claude/settings.json` | `%USERPROFILE%\.claude\settings.json` |
| Codex hook 配置 | `~/.codex/hooks.json` | `%USERPROFILE%\.codex\hooks.json` |
| DSH 只读会话缓存 | `~/.dsh/storages/session_projcache/sessions/` | 同左（用户主目录下） |

配置目录可用 `SOULFLOAT_CONFIG_DIR` 覆盖，Agent 状态目录可用 `SOULFLOAT_STATE_DIR` 覆盖，`CLAUDE_CONFIG_DIR` / `CODEX_HOME` 也被尊重。

配置只有一个事实源：磁盘上的 `config.json`。写入固定走「校验 → 备份（最多 10 份）→ 临时文件 → 原子替换」，Unix 下权限 0600；校验失败就完全不写盘。CLI / MCP 改完，App 一秒内重读重排；界面保存时如果发现文件被外部改过，会先拒绝并保留你的编辑，再点一次保存才会覆盖。配置是 v2 格式（`version: 2`），字段包括 `theme`、`mode`、`size`、`show_names`、`auto_hide`、`motion`、`cols`、`buttons`、`extras`、`hide_logo`、`takeover_taskbar`、`show_installed_agents`。

## 隐私与联网

- **不联网**：SoulFloat 自身不发起任何网络请求，也不内置统计、更新检查或遥测。会访问网络的只有你主动配置并触发的动作（例如打开网址交给系统浏览器、运行你自己写的脚本）。
- **不监听端口**：没有 HTTP / TCP / UDP 服务。MCP 走 stdio，hook 通过本机 CLI 写文件，配置与状态都是本机文件。
- **只读本地会话**：DSH 缓存与 WorkBuddy / Qoder 数据库以只读方式打开，不修改宿主数据。
- **不打包 Agent 图标**：图标只在本机读取；找不到时显示应用名。

## 窗口避让

| | 做法 | 效果 |
| --- | --- | --- |
| Windows | 向系统登记 AppBar（和任务栏同一机制） | 最大化、双击标题栏、贴靠时由系统避开；退出时注销 |
| macOS | 用辅助功能每 40ms 检查前台窗口，越过条时收窄到条左侧；条自己变宽时主动收窄挡住的窗口 | 最大化、双击标题栏、拉边缘会避开；系统没有预留接口，双击标题栏会先放大再在约 40ms 内收回，可能闪一下；全屏窗口不动 |

macOS 的条从菜单栏下沿开始，不盖时钟和状态图标。自动隐藏开启后不再占用工作区，展开时也不再次预留。

## 命令行

构建后的二进制路径：macOS 是 `build/SoulFloat.app/Contents/MacOS/soul-float`，Windows 是 `src-tauri\target\release\soul-float.exe`。

```bash
soul-float --status                 # 配置路径、来源、权限、动作目录概况
soul-float --actions                # 83 个动作的目录与本平台是否支持
soul-float --config-get             # 读当前配置
echo '{...}' | soul-float --config-set
soul-float --config-reset
soul-float --run maximize           # 执行动作
soul-float --run hotkey "Ctrl+Shift+T"
soul-float --agents-status          # hook 状态、安装记录
soul-float --agents-sessions        # 面板看到的完整会话列表
soul-float --windows                # 当前桌面窗口
soul-float --window-focus <id>      # 另有 --window-minimize / --window-close
soul-float --help
```

除 `--help` 外，所有命令都在 stdout 只输出一个 JSON 对象，带 `version: 1`、`ok`，数据在 `data` 或 `error` 里；日志走 stderr。动作执行前会先把焦点还给最近的前台应用，失败时明确返回原因。

## MCP

`mcp/server.mjs` 是一个 stdio MCP 服务：只把 CLI 的能力包装成工具，不直接读写配置文件、不监听端口。先 `npm ci`，然后：

```bash
node mcp/server.mjs             # stdio
node mcp/server.mjs --list      # 工具清单
```

在 MCP 客户端里配置（路径替换成你的绝对路径）：

```json
{
  "mcpServers": {
    "soul-float": {
      "command": "node",
      "args": ["/absolute/path/to/soul-float/mcp/server.mjs"],
      "env": {
        "SOULFLOAT_BIN": "/absolute/path/to/soul-float/build/SoulFloat.app/Contents/MacOS/soul-float"
      }
    }
  }
}
```

不设 `SOULFLOAT_BIN` 时，按 `src-tauri/target/release`、`build/SoulFloat.app`、`src-tauri/target/debug` 的顺序找二进制。提供的工具是：`soul_float_status`、`soul_float_actions`、`soul_float_config_get`、`soul_float_config_validate`、`soul_float_config_set`、`soul_float_config_reset`、`soul_float_run`。`soul_float_run` 会真的操作前台窗口或系统，执行前请确认动作 id 与参数；失败会通过工具结果的 `isError` 返回，不会让服务崩溃。MCP 依赖 `@modelcontextprotocol/server`，测试还需要 `@modelcontextprotocol/client` 与 `playwright-core`，都声明在 `package.json` / `package-lock.json` 里。

## 开发与校验

```bash
npm ci
npm run check        # 先构建 debug 二进制，再跑 S1 与下面 6 层
npm run style        # 只跑 S1 样式与静态检查（JSON / JS / CSS / rustfmt / clippy）
```

| 层 | 命令 | 内容 |
| --- | --- | --- |
| 准备 | `cargo build --manifest-path src-tauri/Cargo.toml` | 刚构建的 debug 二进制 |
| S1 | `node scripts/style-check.mjs` | JSON、JS 语法、CSS 变量与括号、`index.html` 引用、rustfmt、clippy |
| L1 | `cargo test --manifest-path src-tauri/Cargo.toml` | 几何、配置、动作、Agents 状态等纯逻辑 |
| L2 | `node scripts/smoke.mjs` | CLI、JSON 形状、配置校验 / 备份 / 迁移 |
| L3 | `node scripts/gui-check.mjs` | 用真实前端代码在 Chrome 里渲染并点击（需要本机 Chrome） |
| L4 | `node scripts/e2e-agents.mjs` | 真装 hook、写事件、poll、清理 |
| L5 | `node scripts/mcp-check.mjs` | 走真正的 stdio MCP 协议 |
| L6 | `node scripts/wiring-check.mjs` | 前端 invoke 与 Rust 注册命令的名称 / 参数接线 |

所有测试都用临时目录，不打开真实窗口，不执行真实系统动作，也不碰真实用户配置；完整日志在 `build/check/run.log`。单独的脚本也可以按上表逐条运行。

GitHub Actions 的 `ci.yml` 在 `macos-latest` 与 `windows-latest` 上跑同一套 `npm run check`；`release.yml` 在 `v*` 标签上先复用这套测试，再构建 macOS universal 与 Windows x64 预览并发布。macOS 打包、ad-hoc 签名、安装器与发版脚本都在本仓库的 `scripts/` 里。

## 目录

```
src-tauri/src/core.rs       条的几何、列数吸附、窗口收窄、动作目录与配置模型
src-tauri/src/config.rs     配置读写、备份、原子写、v1 迁移
src-tauri/src/platform/     macOS 与 Windows 系统操作、窗口避让
src-tauri/src/app.rs        条、「更多」、设置、提示条窗口
src-tauri/src/agents.rs     Agents 会话采集、hook 安装与清理
src-tauri/src/cli.rs        命令行入口
web/                        界面（条、更多、提示条、设置共用一份）
scripts/build.mjs           平台无关的构建入口
scripts/build-app.sh        组装 macOS .app 并做 ad-hoc 签名
scripts/package.sh          打 universal zip / dmg 与 SHA256SUMS
scripts/install.mjs         把 .app 装到 /Applications（可选）
scripts/check.mjs           一条命令跑完自动校验
scripts/style-check.mjs     JSON / JS / CSS / rustfmt / clippy 静态检查
scripts/smoke.mjs / gui-check.mjs / e2e-agents.mjs / mcp-check.mjs / wiring-check.mjs
mcp/server.mjs              stdio MCP 服务
```

## 已知限制

- 只贴主显示器右侧，不支持多显示器。
- macOS 没有系统级的屏幕预留接口：窗口避让是事后修正，双击标题栏时可能看到一次闪动；全屏窗口不避让。
- macOS 的按键注入按 ANSI 键码表，非 ANSI 键盘布局下标点类主键可能对不上。
- macOS 的窗口列表只含当前屏幕上的窗口；最小化的窗口不在列表里，没有「屏幕录制」权限时标题可能为空。窗口清单与动作在 Windows 上有真机验证；macOS 的窗口动作目前只做过代码级与界面桩校验。
- Windows 的条不抢焦点（`focusable(false)`）：焦点不在条上时 Esc 不作用于编辑 / 拖动 / 会话小窗，请点空白或「完成」退出。默认保留任务栏按钮与 Alt+Tab；打开「接管任务栏」后独立 Agent 窗口会从两者中隐藏，关闭开关或退出即恢复。
- Windows 上 DSH 进程按可执行文件名（`dsh.exe` / `DeepSeek Harness.exe`）识别；裸 `node.exe` 形态的 CLI 暂不显示 DSH 图标。
- WorkBuddy / WorkBuddy AI / Qoder 没有可靠的实时状态，统一显示「未知」；Trae 只显示独立窗口，不采集会话。
- DSH 会话不列 `subagent.identity` 非空的子 Agent 会话；不带该字段的 Orca 辅助 ACP 会话可能没有标题，按 cwd 兜底显示。
- macOS 的「最小化」连点时，当前应用窗口收完后会继续收下一个应用的最前窗口；其他窗口动作不会跨应用。启动后系统里可能多出一个属于本进程的 500×500 屏外隐藏窗口，它不显示在屏幕上，也不影响功能。
- 「退出应用」动作在 macOS 发 ⌘Q，在 Windows 发 Alt+F4（关掉的是前台窗口，不保证整个应用退出）；它不是系统强制退出。
- 当前预览包只有 ad-hoc 签名（没有 Developer ID，也未公证）；Gatekeeper 需要「仍要打开」，更新后可能需要重新授权。

## 许可

SoulFloat 以 [AGPL-3.0-only](LICENSE)（GNU Affero General Public License v3.0 only）发布，版权行：Copyright (C) 2026 aeeo。

- 源码：[github.com/aeeo/soul-float](https://github.com/aeeo/soul-float)。每个发布 tag 都指向对应的完整源码；最新标签是 [v0.1.1](https://github.com/aeeo/soul-float/tree/v0.1.1)，也可直接下载 GitHub 为该 tag 生成的 [源码归档](https://github.com/aeeo/soul-float/archive/refs/tags/v0.1.1.tar.gz)。
- 如果你分发修改版，AGPL 要求同时提供完整对应源码（包括你对它的修改）并保留许可声明。
- 第三方许可与声明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)；Lucide 图标的 ISC 声明也保留在 `web/icons.js` 文件头。
