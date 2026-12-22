# SoulFloat Agent 对接协议（v1）

> 2026-12-21。当前行为基线见 [`agents-contract.md`](agents-contract.md)（冻结：只观察、不启动/托管 Agent、不装高频 hook）。本文件是后续多来源目标协议，不修改基线；任何行为变化先改基线、快照测试。方案流程图见 [`agent-integration-flow.md`](agent-integration-flow.md)。界面与窗口动作见 [`README.md`](../README.md)；上游调研底稿不进仓库。
>
> 这是 v1 目标契约，不是“已接入”的说明。当前代码只实现 L0 与自有状态源（Claude / Codex hook 与本地历史兜底、DSH 缓存）以及 WorkBuddy / WorkBuddy AI / Qoder 的自有读取；**agentsview 已于 2026-12-21 预研后判定 no-go，不再作为 L1 目标或运行时**；Numbat、Open Island、Coucou、cmux 只作为 L2 规则参考，不作运行时。

## 1. 目标

- 保留现有能力：13 家应用的窗口识别与切换、Claude / Codex 的六态状态机（均含 blocked）、DSH 的只读缓存状态（五态）、WorkBuddy / WorkBuddy AI / Qoder 的只读会话、Agent 待办。
- L1 只保留现有自有读取（DSH / WorkBuddy / WorkBuddy AI / Qoder，以及 Claude / Codex 的本地历史只读兜底）；不引入通用档案源。新增通用的 L1 来源必须单独评估，不能依赖常驻 daemon 或监听端口。Claude / Codex 历史兜底明确依赖宿主当前的本地格式（Codex `state_*.sqlite`、Claude `projects/*.jsonl`），宿主改格式就读不到，算空来源。新来源的钩子规则参考 Numbat / Open Island / Coucou / cmux 的回合边界与权限事件；Claude / Codex 的自有 hook 与 DSH 缓存保留。
- 一条会话可以由多个来源拼成，但每项能力都要声明等级：**有档案不等于有实时状态，有事件不等于有“完成”**。
- 只观察，不启动、不托管 Agent；不装 `PreToolUse` / `PostToolUse` 等高频 hook。
- 不拿 CLI 的接入能力冒充桌面版能力；CLI 与桌面版使用不同的 `agentId`。

## 2. 来源与职责

“运行时”指 soul-float 直接启动或依赖的组件；“规则参考”只取事件名、配置路径和映射，不作为运行依赖。

| 来源 | 角色 | 提供 | 不提供 | 运行时 | 许可 |
| --- | --- | --- | --- | --- | --- |
| soul-float 窗口层 | L0 窗口 | 进程 / 窗口识别、切换、最小化、关闭 | 会话状态 | 是（自有） | AGPL-3.0-only |
| agentsview | L1 档案（**no-go**） | 70 多个入口的会话路径 / 格式解析；会话列表、标题、目录、时间、历史、搜索、用量 | 2026-12-21 预研：当前 13 家只新增 OpenCode；Qoder 换源会丢会话；无 daemon 时拿不到标题 | 否 | MIT |
| Numbat | L2 规则参考 | 28 家采集覆盖（钩子 / 插件 / OTLP / 静态取证）与事件归一；可参考的钩子配置/事件名；12 家历史取证 | 可直接运行的整套钩子安装（会装工具级事件，当前契约不允许）、“完成 / 被卡住”事件 | 否 | Apache-2.0 |
| Open Island | L2 规则参考 | 16 家钩子配置、实时状态、审批模型、跳回终端/IDE | 可运行库、Windows 实现 | 否 | GPL-3.0 |
| Coucou | L2 规则参考 | 12+ 家规范事件、`--agent` 通用接法、审批限制 | 可运行库、完整审批 | 否 | MIT |
| cmux | L2 规则参考 | 13 家钩子安装表（恢复会话 / 通知） | 状态模型、可运行库 | 否 | GPL-3.0-or-later + 部分 BUSL |
| soul-float 自有 hook | L3 回合状态（Claude / Codex） | 回合边界事件 + 六态状态机 + 等待确认；Claude 7 个事件（含 `Interrupt` / `StopFailure` / `SessionEnd`），Codex 5 个事件（含 `Interrupt`，无 `SessionEnd`） | 新来源的钩子规则 | 是（保留） | AGPL-3.0-only |
| soul-float 自有缓存 | L3 回合状态（DSH 例外） | projcache 的回合 / 问题判断：working / waiting / done / idle / unknown；done 只在回合明确关闭后的 10 分钟窗口内；不产出 blocked | 新来源 | 是（保留） | AGPL-3.0-only |

> 当前契约 §4.2 不装工具级 hook。因此 Numbat / Open Island / Coucou / cmux 只提供“哪个 Agent 在哪个文件里、回合边界/权限事件叫什么”的规则；实际安装由 soul-float 的通用安装器完成，只写回合边界和权限事件，不写 `PreToolUse` / `PostToolUse` 等每一次工具调用都会触发的事件。

## 3. 能力等级

| 等级 | 名称 | 会话面板能看到 | 不能声明 | 来源 |
| --- | --- | --- | --- | --- |
| **L0** | 窗口 | 识别、切换、最小化、关闭；没有会话列表 | 任何会话状态 | soul-float 窗口层 |
| **L1** | 档案 | 会话列表、标题、目录、时间、历史、搜索、用量 | 正在干活、等待确认、完成、被卡住 | 自有读取（DSH / WorkBuddy / WorkBuddy AI / Qoder）+ Claude / Codex 本地历史兜底；不设通用档案源 |
| **L2** | 实时事件 | 会话开始/结束、提问、权限事件；最多推出干活 / 空闲 / 等待 / 未知 | **完成、被卡住**；没有显式权限事件时不能算等待；不装工具级事件 | Numbat / Open Island / Coucou / cmux 的规则参考 |
| **L3** | 回合状态 | 干活 / 空闲 / 完成 / 等待 / 未知；有中断语义时含被卡住 | 控制 / 审批（本版不做） | 自有 hook + 状态机；DSH 用自有缓存，只有五态 |

进入条件：

- L2 至少要能拿到会话开始/结束、提问、权限事件中的一类，并且明确不含“完成 / 被卡住”；只装回合边界和权限事件，不装工具级事件。
- L3 必须有显式的 `Stop` / `Interrupt` / `StopFailure` 语义，或自有缓存能明确证明回合关闭（DSH 例外），且经过真机验证；只凭上游覆盖表不能升级。Claude 已安装 `Interrupt` / `StopFailure`；DSH 仍只有五态（无 `blocked`）。
- 控制 / 审批层（ACP）不在 v1；当前契约只观察，不启动、不托管 Agent，若要引入需另立契约。

## 4. 一条会话怎么拼

### 4.1 字段

| 字段 | 含义 | 负责方 |
| --- | --- | --- |
| `agentId` | soul-float 的稳定 id（如 `claude`、`codex`、`dsh`） | 自有配置 |
| `nativeSessionId` | 来源自己的会话 id；可能不存在 | 各来源 |
| `title` / `cwd` / `updatedAt` | 标题、目录、更新时间 | 元数据优先 L1；缺失时用实时事件或目录兜底 |
| `state` | 六态之一 | L3（hook 或自有缓存）> L2 > `unknown` |
| `stateSource` | `hook` / `l2` / `own-cache` / `none` | 融合层 |
| `tier` | 这一行实际达到的最高等级；多来源取最高，能力仍按能力表逐项列 | 由来源能力计算，不手填 |
| `sources` | 这一行用到的来源列表 | 融合层 |
| `windowKey` | 自有窗口句柄；只用于切换/最小化/关闭 | L0 |
| `verifiedAt` | 该 Agent 最近一次真机验证日期 | 验收记录 |

### 4.2 每个字段归谁

- **窗口身份、切换、最小化、关闭**：只由 L0 负责，任何上游不参与。
- **标题、目录、历史、用量**：优先 L1 档案；档案没有时用实时事件里的标题/目录，再没有就用目录名。
- **状态**：L3 优先（Claude / Codex 用 hook；DSH 用自有缓存）；没有 L3 才用 L2；都没有就是 `unknown`。
- **更新时间**：取各来源最大值；**更新时间不是“正在运行”的证据**。
- **正在运行**：只看窗口/进程，或 L2/L3 的活跃事件 / 自有缓存；DSH 在进程探测不可用时沿用现有“近 12 小时会话”兜底；L1 的历史记录永远不能单独把 Agent 标成运行中。
- **等级与能力**：按 §6 的来源表计算，不能为了 UI 好看手动调高。

### 4.3 对齐、去重、降级

1. 先按 `agentId + nativeSessionId` 对齐；不同来源的 id 不保证相同。
2. 没有共同 id 时，只在“同一 `agentId` + 同目录 + 同标题 + 相近时间”的对齐结果里补元数据；**不能把实时状态挂到一条没有对齐的档案上**。
3. 同一个 key 只保留一条；重复时取更新时间较新的那条，但状态仍按 `stateSource` 规则取，不按时间新就当实时。
4. 没有状态来源就是 `unknown`；L2 永不产出 `done` / `blocked`；安静不能当完成。
5. CLI 与桌面版分别建 `agentId`，不能互相借用覆盖。
6. 等级升级必须同时更新 `verifiedAt` 和验收记录；上游名单出现不代表本机可用。

## 5. 事件映射

### 5.1 L3：自有 hook（当前 Claude / Codex）

| 宿主动作 | 当前安装来源 | 状态 | 说明 |
| --- | --- | --- | --- |
| `SessionStart` | Claude、Codex | `idle` | 会话已开、还没提交提示词 |
| `UserPromptSubmit` | Claude、Codex | `working` | 提交了新提示词 |
| `PermissionRequest` | Claude、Codex | `waiting` | 正在等权限确认 |
| `Stop` | Claude、Codex | `done` | 这一回合正常结束 |
| `SessionEnd` | 仅 Claude | 移除 | 会话结束 |
| `Interrupt` | Claude、Codex | `blocked` | 被中断 |
| `StopFailure` | 仅 Claude | `blocked` | 回合因错误失败 |
| 其他/认不出 | — | 保持原状态；新建则 `unknown` | 不猜成完成 |

- `working` 超过 30 分钟没有新事件降级为 `unknown`；只降不升，绝不降成 `done`。
- Claude 7 个事件：`SessionStart`、`UserPromptSubmit`、`PermissionRequest`、`Stop`、`Interrupt`、`StopFailure`、`SessionEnd`；Codex 5 个事件：`SessionStart`、`UserPromptSubmit`、`PermissionRequest`、`Stop`、`Interrupt`（无 `SessionEnd`）。`StopFailure` 只给 Claude。
- 未安装的 `PreToolUse` / `PostToolUse` / `PostToolBatch` 已映射为 `working`（不覆盖 `waiting`）；v1 不安装这些逐工具事件，只有手动送入才生效。
- Claude 已安装并接入 `Interrupt` / `StopFailure`；这两条事件只用于回合级失败，不装工具级事件。
- Claude / Codex 保持现有事件集，不叠加 Numbat 的钩子，避免双重钩子。

### 5.2 L2：回合边界与权限事件（规则参考）

| 规则事件 / 来源事件 | 映射 | 限制 |
| --- | --- | --- |
| `session.start` | `idle` | — |
| `prompt.user` | `working` | — |
| `permission.requested` | `waiting` | 仅报告该事件的 Agent；当前选用的规则参考（Numbat）对 OpenCode 只给决策结果，不代表 OpenCode 本身没有权限请求事件；原生事件待验证；Windsurf 没有权限遥测 |
| `session.end` | 移除 | — |
| `message.assistant` | **不改变状态** | 参考来源把 `Stop` 与普通 assistant 消息合并，不能当 `done` |

- L2 **不产生 `done` / `blocked`**；没有显式权限请求时不产生 `waiting`。
- L2 不安装工具级事件，因此不接收工具 / 命令 / 文件 / 网络事件；如果手动送入也不改六态。
- L2 里只有显式 `permission.requested` 产生的 `waiting` 才计入 Agent 待办；L3 和自有缓存的 `waiting` 照旧全部统计。

### 5.3 L1

- L1 不提供状态；有 L1 没有 L2/L3 时，状态就是 `unknown`（或保留现有自有缓存的状态）。

## 6. Agent 对接表

### 6.1 当前 13 家：来源与目标等级

| id | 名称 | L1 档案（自有读取） | L2 事件规则（参考） | L3 回合状态（自有） | 现状 → 目标 | 备注 |
| --- | --- | --- | --- | --- | --- | --- |
| `claude` | Claude Code | 本地历史兜底（只读，unknown） | 不叠加 | 有：7 个事件（含 Interrupt / StopFailure / SessionEnd） | L3（六态）→ L3（保留） | 保留现有 hook/状态机；不叠 Numbat |
| `codex` | Codex | 本地历史兜底（只读，unknown） | 不叠加 | 有：5 个事件（含 Interrupt；无 SessionEnd） | L3（六态）→ L3（保留） | 保留现有 hook/状态机，不叠 Numbat |
| `dsh` | DSH | 自有缓存（projcache） | — | 有：自有缓存五态（无 blocked） | L3（五态）→ L3（保留） | 保留 projcache 等待/完成判断；持久会话目录兜底；不叠 Numbat |
| `workbuddy` | WorkBuddy | 自有 SQLite | — | — | L1（自有）→ L1（保留） | agentsview no-go；不换源 |
| `workbuddy-ai` | WorkBuddy AI | 自有 SQLite | — | — | L1（自有）→ L1（保留） | 第三方无；保留现有读取 |
| `qoder` | Qoder | 自有 SQLite | —（只有 CLI 规则参考） | — | L1（自有）→ L1（保留） | agentsview 换源会丢当前会话；不能替换 |
| `trae` | Trae | — | — | — | L0 → L0 | 没有可用读路；agentsview no-go |
| `opencode` | OpenCode | —（可选单独立项读本地库） | 有（规则参考，待验证） | — | L0 → L0 | 当前不接；只有历史可选；不借 agentsview |
| `deepai` | DeepAI Code | — | — | — | L0 → L0 | 无上游 |
| `doubao` | 豆包 | — | — | — | L0 → L0 | 无上游 |
| `qianwen` | 千问 | — | — | — | L0 → L0 | 桌面版无上游；Qwen Code CLI 另建 id |
| `kimi` | Kimi | — | —（Kimi Code 是 CLI，另建 id） | — | L0 → L0 | 本机没有可用数据；Kimi Work 不是当前这个 Kimi；Kimi CLI / Kimi Code 另建 id |
| `windsurf` | Windsurf | — | 有（规则参考，待验证） | — | L0 → L0 | 本机没有可用数据；agentsview no-go |

> 说明：agentsview 的 2026-12-21 预研已否决统一档案方案；当前 L1 的来源仍是现有自有读取，不再做替换。OpenCode 若要历史，只能单独立项读本地库，不共享 agentsview。

### 6.2 能力声明

图例：`✓` 当前可用；`△` 部分可用或有例外；`—` 没有。

| id | 列表/历史 | 实时状态 | 等待确认 | 完成/被卡住 | 切窗口 |
| --- | --- | --- | --- | --- | --- |
| `claude` | ✓ | ✓ | ✓ | ✓（完成 / 被卡住） | ✓ |
| `codex` | ✓ | ✓ | ✓ | ✓ | ✓ |
| `dsh` | ✓ | ✓（自有缓存） | ✓（自有缓存） | △（只有完成；无被卡住） | ✓ |
| `workbuddy` | ✓ | — | — | — | ✓ |
| `workbuddy-ai` | ✓（自有） | — | — | — | ✓ |
| `qoder` | ✓ | — | — | — | ✓ |
| `trae` | — | — | — | — | ✓ |
| `opencode` | —（可选单独立项） | — | — | — | ✓ |
| `deepai` | — | — | — | — | ✓ |
| `doubao` | — | — | — | — | ✓ |
| `qianwen` | — | — | — | — | ✓ |
| `kimi` | — | — | — | — | ✓ |
| `windsurf` | — | — | — | — | ✓ |

### 6.3 扩展池

- **L1**：不设通用档案源；保留现有自有读取和 Claude / Codex 本地历史兜底。OpenCode 历史若要做，单独立项读本地库。
- **L2 候选**：Numbat / Open Island / Coucou / cmux 的其余规则参考来源只按回合边界/权限事件接入，不宣称完成/被卡住。
- **L3**：v1 只有 Claude / Codex 与 DSH 自有缓存。新增 L3 必须能拿到显式 `Stop` / `Interrupt` / `StopFailure` 语义，或自有缓存能明确证明回合关闭，并真机验证。
- **控制 / 审批**：不在 v1；当前契约只观察，不启动、不托管 Agent。

## 7. 新增 / 升级一个 Agent 的流程

1. 先确认当前契约 `docs/agents-contract.md` 是否允许这次行为变化；不允许就先改契约、快照测试，再写代码。
2. 确定 L0：窗口/进程识别，补进应用表。
3. 查 L1：先看是否有稳定、只读、无需 daemon 的本地来源；没有就停在 L0；不引入通用档案源或内部表结构。
4. 查 L2：Numbat / Open Island / Coucou / cmux 是否有该 Agent 的回合边界或权限事件规则；有就只按规则装这些事件，不装工具级事件，并确认它是事件级、不是六态。
5. 只有显式 `Stop` / `Interrupt` / `StopFailure` 语义，或自有缓存能明确证明回合关闭，并且真机验证具备时，才允许 L3；不能因为“上游有 hook”就升级。
6. CLI 与桌面版分别建 `agentId`；不能把 Qwen Code 的能力记到千问桌面，或把 Kimi Code 记到 Kimi 桌面。
7. 补 fixture / 验收用例，更新本表，记录 `verifiedAt`；不能只改 UI。
8. 上游升级后重跑验收；钩子规则变化要重新安装并核对。

## 8. 维护与验收

- **当前行为基线**：`docs/agents-contract.md` 冻结的是现有行为；本协议是目标设计。任何来源、事件、字段变化都必须同步改基线、快照测试。
- **不新增外部运行时**：agentsview 已否决；自有代码按 AGPL-3.0-only。
- **L2 规则参考，不作运行时**：Numbat（Apache-2.0）、Open Island（GPL-3.0）、Coucou（MIT）、cmux（GPL-3.0-or-later + 部分 BUSL）。只参考数据/行为，不拷代码；只装回合边界/权限事件，不装工具级事件。
- **agentsview（no-go）**：2026-12-21 预研实测：对当前 13 家净新增只有 OpenCode；Qoder 换源会丢当前会话，WorkBuddy 默认会漏 one-shot；无 daemon 时拿不到标题，带标题的 `session list` 会自启 daemon/监听端口。不得再把它作为统一档案后端；只有上游未来提供版本化、无 daemon、只读、带标题的列表接口时才重新评估。
- **Numbat**：只作 L2 规则参考，不安装它的整套钩子；静态取证不接入 L1，L1 保持现有自有读取（含 Claude / Codex 历史兜底）。它没有“完成/被卡住”的承诺不变。
- **自有 L3**：Claude 7 个事件（`SessionStart`、`UserPromptSubmit`、`PermissionRequest`、`Stop`、`Interrupt`、`StopFailure`、`SessionEnd`）；Codex 5 个事件（含 `Interrupt`、无 `SessionEnd`）；不增加逐工具事件；`working` 超时降级 `unknown`，绝不冒充完成。
- **DSH 自有缓存**：保留 working / waiting / done / idle / unknown 与 10 分钟 done 窗口、30 分钟 working stale、近 12 小时运行兜底；不产出 blocked。
- **当前仍由我们自己维护**：窗口层、Claude / Codex hook、DSH 缓存、WorkBuddy / WorkBuddy AI / Qoder SQLite 读取、L2 通用安装器、融合/状态机与验收。
- **退出条件**：只有上游能在“不启动 Agent、不装工具级事件、不开监听端口”的前提下提供可运行采集，才把 L2 从规则参考升级为运行时；否则保留自有通用安装器。
- **测试**：状态映射 fixture、L1/L2 不能产出 `done`、L2 待办只统计显式 `waiting`、L3/自有缓存的 waiting 照旧全量统计、来源对齐/降级、没有状态来源时显示 `unknown`；延续现有 `npm run check` 的临时环境方式。
- **巡检**：关注 Numbat 的 coverage matrix / 事件表、Open Island / Coucou / cmux 的钩子表；agentsview 只在出现“无 daemon、只读、带标题”的版本化接口时重新评估。每次核对后更新 `verifiedAt` 和本表。

## 9. 参考项目（2026-12-21 快照）

| 项目 | 维护情况 | 许可 | 用法 |
| --- | --- | --- | --- |
| [agentsview](https://github.com/kenn-io/agentsview) | 6,754★；2026-12-21 仍有推送；v0.52；657 forks | MIT | 原 L1 目标（2026-12-21 预研后 **已否决**） |
| [Numbat](https://github.com/perplexityai/numbat) | 1,207★；2026-12-18；Perplexity 维护；135 forks | Apache-2.0 | L2 规则参考（不作运行时） |
| [Open Island](https://github.com/Octane0411/open-vibe-island) | 2,128★；2026-12-09；16 家；macOS | GPL-3.0 | L2 规则参考 |
| [Coucou](https://github.com/Louis-CFM/coucou) | 7,731★；2026-12-19；12+ 家；三平台 | MIT | L2 规则参考 |
| [cmux](https://github.com/manaflow-ai/cmux) | 29,261★；2026-12-21；13 家；macOS | GPL-3.0-or-later + 部分 BUSL | L2 规则参考 |

> Star / 推送时间是核对时的快照，不是长期承诺；判断维护情况以发布记录和最近提交为准。

## 10. 本版不做

- 不启用 ACP 控制/审批；当前契约只观察，不启动、不托管 Agent。
- 不把 Numbat / Open Island / Coucou / cmux 作为运行时依赖；只参考回合边界/权限事件规则，不装工具级 hook。
- 不只靠 Numbat 升到 L3；没有显式 `Stop` / `Interrupt` / `StopFailure` 或自有缓存能证明回合关闭，就不宣称完成/被卡住。
- 不再把 agentsview 作为 L1 后端；不为它引入 daemon、监听端口或内部 SQLite 依赖。
- 不把 agentsview 的历史会话当成正在运行。
- 不把 CLI 的支持记到桌面版名下。

这套约定的目的是：**规则可以借鉴上游，运行时保持小而可控；soul-float 保留窗口层、回合状态机、Claude / Codex hook、DSH 缓存、WorkBuddy / WorkBuddy AI / Qoder 读取、融合对齐和验收，并且不对用户夸大能力。**
