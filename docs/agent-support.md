# Agent 支持地图

> 当前行为基线与事件、字段细节见 [agents-contract.md](agents-contract.md)；目标协议见 [agent-integration-protocol.md](agent-integration-protocol.md)。

2026-12-21 预研后，agentsview 判定 **no-go**：对当前 13 家只有 OpenCode 是净新增；Qoder 换源会丢会话，WorkBuddy 也需额外过滤；而且不启后台服务时拿不到会话标题。它不再作为 L1 后端。**本表同时列出当前 13 家和其它主流 Agent，明确支持与不支持。**

## 当前 13 家

| Agent | 接入方式 | 等级 | 能看到 | 看不到 / 不支持的原因 |
| --- | --- | --- | --- | --- |
| Claude Code | hook（7 个事件）+ 本地历史兜底 | L3 六态（历史 unknown） | 会话列表、干活、等你、完成、被卡住 | — |
| Codex | hook（5 个事件）+ 本地历史兜底 | L3 六态（历史 unknown） | 会话列表、干活、等你、完成、被卡住 | 没有 `SessionEnd`，会话结束后的清理不完整 |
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

## 其它主流 Agent（当前未接入）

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

## 其它会话来源

- **DSH**：只读 `~/.dsh/storages/session_projcache/sessions/*.json`（归档会话已过滤，子 Agent 会话不列，按宿主更新时间最多显示 50 条）。没有独立桌面窗口时，按进程识别 DSH（Windows 看 `dsh.exe` / `DeepSeek Harness.exe`，macOS 用 `pgrep` 匹配 `@deepseek-ai/dsh`），探测不可用才退回近 12 小时的会话。可用 `SOULFLOAT_DSH_DIR` 指向其他 profile。
- **WorkBuddy / WorkBuddy AI / Qoder**：只读本地 SQLite 会话库（WorkBuddy 的 `workbuddy.db`、Qoder 的 `main.sqlite`），不写库。库被宿主占用或写坏时保留上一轮结果。没有可靠的实时状态：数据状态是 `unknown`，列表不画状态点也不写「未知」，只在底部说明本地会话库没有实时状态。
- **Trae**：暂只识别独立窗口，不采集会话（本机数据不是可读的明文库）。
- **Claude Code / Codex**：旧会话会从宿主本地历史只读兜底——Codex 读 `$CODEX_HOME/state_<n>.sqlite` 的 `threads`（未归档、`thread_source` 是 `user` 或空），Claude 读 `$CLAUDE_CONFIG_DIR/projects/**/*.jsonl`（跳过 `subagents/`）。同一 id 有 hook 会话时以 hook 为准；历史会话 `state=unknown`，不画状态点、不写「未知」，只在底部说明含本地历史。只读，不写宿主文件；读不到就当空。
