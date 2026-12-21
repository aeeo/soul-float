# SoulFloat Agent 对接方案流程图

> 配合 [`agent-integration-protocol.md`](agent-integration-protocol.md) 与 [`agents-contract.md`](agents-contract.md)。当前契约冻结：只观察、不启动/托管 Agent、不装工具级 hook、不监听端口。

## 1. 总览：数据从哪来、怎么合并

```mermaid
flowchart TD
  subgraph SRC["数据来源（只观察）"]
    W["L0 窗口层（自有）<br/>进程/窗口识别、切换、最小化、关闭"]
    AV["L1 档案：agentsview（目标运行时，尚未接入）<br/>70+ 入口；一次性 CLI / 只读文件 / SQLite<br/>不启动 daemon，不监听端口"]
    REF["L2 规则参考<br/>Numbat / Open Island / Coucou / cmux<br/>只取回合边界 / 权限事件"]
    HOOK["L3 自有 hook<br/>Claude / Codex 事件集 + 状态机"]
    CACHE["L3 自有缓存<br/>DSH projcache（五态）"]
  end

  REF --> INSTALL["soul-float 通用安装器<br/>只装回合边界 / 权限事件<br/>不装工具级 hook"]
  INSTALL --> EV["L2 实时事件<br/>session.start / prompt.user / permission.requested / session.end"]
  AV --> META["元数据<br/>title / cwd / history / usage"]
  W --> WIN["窗口身份与动作"]
  HOOK --> STATE3["L3 回合状态"]
  CACHE --> STATE3
  EV --> STATE2["L2 状态<br/>最多 working / idle / waiting / unknown<br/>不产出 done / blocked"]
  META --> MERGE["融合：一条会话<br/>按 agentId + nativeSessionId 对齐"]
  WIN --> MERGE
  STATE3 --> PICK["状态选择<br/>L3 优先；没有 L3 用 L2；都没有 unknown"]
  STATE2 --> PICK
  PICK --> MERGE
  MERGE --> PANEL["Agents 面板 / 侧栏"]
  MERGE --> TODO["Agent 待办<br/>L3/自有缓存 waiting 全量<br/>L2 仅显式 permission.requested"]
  PANEL --> RUN{"是否算运行中？"}
  RUN -->|"L0 窗口/进程 或 L2/L3 活跃事件 或 自有缓存"| YES["显示运行中 / 状态"]
  RUN -->|"只有 L1 历史记录"| NO["不能当运行中"]
```

## 2. 新增 / 升级一个 Agent 的决策树

```mermaid
flowchart TD
  START["新增 / 升级 Agent"] --> POLICY{"符合冻结契约？<br/>只观察 / 不启动托管 / 不装工具级 / 不监听端口"}
  POLICY -->|"不符合"| ASK["先申请改契约<br/>改 agents-contract.md + 快照测试 + test-cases"]
  ASK -->|"批准"| L0Q
  ASK -->|"不批准"| STOP["不做"]
  POLICY -->|"符合"| L0Q{"L0：窗口/进程可识别？"}
  L0Q -->|"否"| STOP
  L0Q -->|"是"| L0["登记 L0 窗口识别与动作"]
  L0 --> L1Q{"L1：agentsview 有该 Agent？"}
  L1Q -->|"是"| L1["登记 L1 档案<br/>对比现有会话集合；缺失保留旧读取"]
  L1Q -->|"否"| L2Q
  L1 --> L2Q{"L2：有回合边界 / 权限事件规则？"}
  L2Q -->|"是"| L2["只装回合边界 / 权限事件<br/>不装工具级；不产出 done / blocked"]
  L2Q -->|"否"| L3Q
  L2 --> L3Q{"L3：有显式 Stop / Interrupt<br/>或自有缓存能证明回合关闭？"}
  L3Q -->|"是"| L3["可到 L3，真机验证"]
  L3Q -->|"否"| FALL["停在已有最高档<br/>没有状态就 unknown"]
  L3 --> VERIFY
  FALL --> VERIFY["补 fixture / 验收<br/>记录 verifiedAt 与来源版本"]
  VERIFY --> TABLE["更新协议表与能力声明"]
```

## 3. 上游变化与维护

```mermaid
flowchart TD
  A["agentsview 发布 / provider 列表变化"] --> A1["核对 70+ 入口：新增 / 改名 / 移除<br/>只走一次性 CLI / 只读文件"]
  B["Numbat / Open Island / Coucou / cmux 事件表变化"] --> B1["核对 L2 回合边界 / 权限规则<br/>不引入工具级 hook"]
  C["Claude / Codex 上游事件变化"] --> C1["核对现有 5 事件集<br/>Claude 无 Interrupt；Codex 无 SessionEnd"]
  A1 --> GATE["行为/字段/路径变化先改<br/>agents-contract.md + 快照测试 + docs/test-cases.md"]
  B1 --> GATE
  C1 --> GATE
  GATE --> REG["跑 fixture / 13 家回归"]
  REG -->|"通过"| UPDATE["更新 verifiedAt / 协议表"]
  REG -->|"失败"| DEGRADE["保留旧读取 / 降级到已有档<br/>未知不冒充完成"]
  UPDATE --> DONE["正常发布"]
```

## 4. 当前 13 家落点

```mermaid
flowchart LR
  subgraph L3["最高到 L3（自有状态）"]
    Claude["Claude Code<br/>L3；无 blocked"]
    Codex["Codex<br/>L3"]
    DSH["DSH<br/>L3 自有缓存；五态"]
  end
  subgraph L2["目标到 L2（规则参考，待验证）"]
    OpenCode["OpenCode<br/>L1 + L2 规则"]
    Windsurf["Windsurf<br/>L1 + L2 规则"]
  end
  subgraph L1["目标到 L1（agentsview，待验证）"]
    WorkBuddy["WorkBuddy"]
    Qoder["Qoder"]
    Trae["Trae"]
    Kimi["Kimi<br/>Kimi Work"]
  end
  subgraph L1Own["L1 自有（agentsview 未收录）"]
    WorkBuddyAI["WorkBuddy AI"]
  end
  subgraph L0["只有 L0（无上游）"]
    DeepAI["DeepAI Code"]
    Doubao["豆包"]
    Qianwen["千问桌面版"]
  end
```

> 这张图按“最高目标等级”分组，同一家可能同时使用多个来源：Claude / Codex / DSH 也接 L1 档案，WorkBuddy / Qoder / DSH 已有自有读取；Kimi 的 Windows 桌面待验证；Qwen Code / Kimi Code 是独立 CLI，另建 `agentId`；OpenCode / Windsurf 的 L2 不产出 `done` / `blocked`。

## 5. 读图要点

- **箭头是数据流，不是调用链**：上游只提供数据/规则，不接管 soul-float 的窗口、状态机和 UI。
- **L1 只给元数据**：会话列表、标题、目录、历史、搜索、用量；不能把 L1 的历史记录说成“正在运行”，也不能由 L1 产生 `done`。
- **L2 只到事件级**：能推出干活 / 空闲 / 等待 / 未知；没有显式权限事件就不算等待；不产出完成 / 被卡住。
- **L3 是自有状态**：Claude / Codex 走 hook，DSH 走缓存；Claude 当前没有 blocked，DSH 只有五态（没有 blocked）。
- **契约是门禁**：只观察、不启动/托管 Agent、不装工具级 hook、不监听端口。Numbat 整套安装会装工具级事件，所以只能当规则参考；ACP 控制层不在 v1。
- **认不出就是 `unknown`**：任何路径都不能把未知显示成完成。
