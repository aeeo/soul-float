#!/usr/bin/env node
/**
 * SoulFloat 的独立 MCP 服务（stdio）。
 *
 * 只做一件事：把二进制的命令行能力原样暴露成 MCP 工具。
 * 不直接读写配置文件、不自己实现动作、不监听端口——所有事实都来自 CLI，
 * 避免「MCP 一套、CLI 一套、GUI 一套」三份实现漂移。
 *
 *   node mcp/server.mjs            启动 stdio 服务
 *   node mcp/server.mjs --list     只打印工具清单（JSON），用于自检
 *
 * 可选：SOULFLOAT_BIN=/abs/path/to/soul-float
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const CANDIDATES = [
  path.join(PROJECT, 'src-tauri/target/release/soul-float'),
  path.join(PROJECT, 'build/SoulFloat.app/Contents/MacOS/soul-float'),
  path.join(PROJECT, 'src-tauri/target/debug/soul-float'),
];
// Windows 的二进制带 .exe 后缀；补一份候选，否则本机 smoke / MCP 找不到刚构建的产物
if (process.platform === 'win32') CANDIDATES.push(...CANDIDATES.map((p) => `${p}.exe`));
const BIN = process.env.SOULFLOAT_BIN || CANDIDATES.find((p) => fs.existsSync(p));

const SERVER = { name: 'soul-float', version: '0.1.2' };
const INSTRUCTIONS =
  'SoulFloat 是固定在屏幕右侧的一条快捷条：常用快捷键与动作一键直达，宽度可拖（1–5 列），其他窗口最大化时自动避让。' +
  '这里能查它的状态、动作目录和配置，能改配置，也能执行单个动作。' +
  'soul_float_run 会真的操作前台窗口或系统（macOS 需要「辅助功能」权限），执行前先确认动作 id 和参数。';

const BUTTON_SCHEMA = {
  type: 'object',
  properties: {
    id: { type: 'string', description: '动作 id，取自 soul_float_actions' },
    arg: { type: 'string', description: '只有自定义动作（runApp / openUrl / runScript / typeText / hotkey）需要；hotkey 写组合键，如 Ctrl+Shift+T' },
    label: { type: 'string', description: '自定义名称（可选，最多 24 字符）' },
  },
  required: ['id'],
};

const CONFIG_SCHEMA = {
  type: 'object',
  description: '完整的 SoulFloat 配置对象（v2）',
  properties: {
    version: { type: 'integer', description: '配置版本，固定为 2' },
    theme: { type: 'string', enum: ['auto', 'light', 'dark'], description: '主题；auto 跟随系统' },
    mode: { type: 'string', enum: ['pc', 'touch'], description: '电脑模式或平板触摸模式（触摸整体大一号、名称常驻）' },
    motion: { type: 'boolean', description: '动效开关；系统开了「减弱动态效果」时一律关' },
    size: { type: 'string', enum: ['sm', 'md', 'lg', 'xl'], description: '按键大小档位：小 / 标准 / 大 / 特大（电脑单列 40/48/56/64pt，触摸 56/64/72/80pt）；省略按标准档' },
    auto_hide: { type: 'boolean', description: '贴边自动隐藏（默认 false）' },
    hide_logo: { type: 'boolean', description: '隐藏底部程序图标，可在设置里恢复（默认 false）' },
    takeover_taskbar: { type: 'boolean', description: 'Windows 上接管任务栏：隐藏独立 Agent 窗口的任务栏按钮（默认 false；打开后这些窗口同时从 Alt+Tab 消失）' },
    show_installed_agents: { type: 'boolean', description: '侧栏也列出已安装但未运行的 Agent（默认 false，只显示正在运行的）' },
    show_names: { type: 'boolean', description: '是否常驻显示按钮名称；省略时跟随模式' },
    defaults_rev: { type: 'integer', description: '默认条版本（内部字段：3 = 已按当前默认顺序整理过；省略按 1 处理，读入时会自动升级一次）' },
    cols: { type: 'integer', description: '条的列数，1–5' },
    buttons: { type: 'array', description: '条上的按钮，顺序即显示顺序', items: BUTTON_SCHEMA },
    extras: { type: 'array', description: '只放在「更多」里的自定义项（只能是自定义动作）', items: BUTTON_SCHEMA },
  },
  required: ['version', 'theme', 'mode', 'motion', 'cols', 'buttons'],
};

const TOOLS = [
  {
    name: 'soul_float_status',
    description: '读 SoulFloat 的现状：配置路径与来源、当前配置、动作数量与分类、本平台不支持的动作、辅助功能权限。',
    inputSchema: { type: 'object', properties: {} },
    run: () => ['--status'],
  },
  {
    name: 'soul_float_actions',
    description: '列出全部动作目录（id、中文标签、分类、本平台是否支持），用来挑选按钮。',
    inputSchema: { type: 'object', properties: {} },
    run: () => ['--actions'],
  },
  {
    name: 'soul_float_config_get',
    description: '读当前生效的配置。',
    inputSchema: { type: 'object', properties: {} },
    run: () => ['--config-get'],
  },
  {
    name: 'soul_float_config_validate',
    description: '只校验一份配置，不写盘。返回通过或具体问题。',
    inputSchema: { type: 'object', properties: { config: CONFIG_SCHEMA }, required: ['config'] },
    run: (args) => ['--config-validate', JSON.stringify(args.config)],
  },
  {
    name: 'soul_float_config_set',
    description: '校验并保存配置（校验 → 备份 → 原子写）。会覆盖现有配置。',
    inputSchema: { type: 'object', properties: { config: CONFIG_SCHEMA }, required: ['config'] },
    run: (args) => ['--config-set', JSON.stringify(args.config)],
  },
  {
    name: 'soul_float_config_reset',
    description: '恢复默认配置（会覆盖现有配置，旧配置留备份）。',
    inputSchema: { type: 'object', properties: {} },
    run: () => ['--config-reset'],
  },
  {
    name: 'soul_float_run',
    description:
      '执行一个动作：窗口最大化/最小化、显示桌面、音量、截图、锁屏等。' +
      '会真的操作前台窗口或系统；macOS 需要「辅助功能」权限，没有权限会明确报错。',
    inputSchema: {
      type: 'object',
      properties: {
        id: { type: 'string', description: '动作 id，取自 soul_float_actions' },
        arg: { type: 'string', description: '自定义动作的参数：runApp 填应用名，openUrl 填网址，runScript 填脚本路径，typeText 填要输入的文字' },
      },
      required: ['id'],
    },
    run: (args) => (args.arg === undefined || args.arg === null ? ['--run', String(args.id)] : ['--run', String(args.id), String(args.arg)]),
  },
];

function call(tool, args) {
  if (!BIN || !fs.existsSync(BIN)) {
    return {
      text: JSON.stringify({ version: 1, ok: false, error: '找不到 soul-float 二进制；先跑 cargo build --release --manifest-path src-tauri/Cargo.toml' }),
      isError: true,
    };
  }
  const argv = tool.run(args || {});
  const input = argv[0] === '--config-validate' || argv[0] === '--config-set' ? argv[1] : undefined;
  const cliArgs = input === undefined ? argv : [argv[0]];
  const result = spawnSync(BIN, cliArgs, { encoding: 'utf8', input, timeout: 30000 });
  if (result.error) {
    return { text: JSON.stringify({ version: 1, ok: false, error: `调用二进制失败：${result.error.message}` }), isError: true };
  }
  const text = (result.stdout || '').trim() || (result.stderr || '').trim() || `退出码 ${result.status}`;
  return { text, isError: result.status !== 0 };
}

if (process.argv.includes('--list')) {
  process.stdout.write(
    `${JSON.stringify(TOOLS.map((t) => ({ name: t.name, description: t.description })), null, 2)}\n`,
  );
  process.exit(0);
}

let McpServer;
let fromJsonSchema;
let StdioServerTransport;
try {
  ({ McpServer, fromJsonSchema } = await import('@modelcontextprotocol/server'));
  ({ StdioServerTransport } = await import('@modelcontextprotocol/server/stdio'));
} catch (e) {
  process.stderr.write(
    `[soul-float] 协议依赖没装好：${e.code || e.message}\n` +
      '[soul-float] 在仓库根跑一次：npm ci\n',
  );
  process.exit(1);
}

const server = new McpServer(SERVER, { instructions: INSTRUCTIONS });
for (const tool of TOOLS) {
  server.registerTool(
    tool.name,
    { description: tool.description, inputSchema: fromJsonSchema(tool.inputSchema) },
    async (args) => {
      const { text, isError } = call(tool, args);
      // 动作失败属于「结果」而不是「协议错误」，按 MCP 约定用 isError 表达
      return { content: [{ type: 'text', text }], isError };
    },
  );
}

await server.connect(new StdioServerTransport());
