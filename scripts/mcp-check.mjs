#!/usr/bin/env node
/**
 * MCP 检查：走真正的 stdio 协议，确认工具清单、调用和错误返回都还能用。
 *
 * 全程用临时配置 / 状态目录，只调用错误路径里的 --run，不真的执行动作。
 * 用法：node scripts/mcp-check.mjs
 * 可选：SOULFLOAT_BIN=/abs/path/to/soul-float 或把路径作为第一个参数
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Client } from '@modelcontextprotocol/client';
import { StdioClientTransport } from '@modelcontextprotocol/client/stdio';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const DEFAULT_BIN = path.join(
  PROJECT,
  'src-tauri',
  'target',
  'debug',
  process.platform === 'win32' ? 'soul-float.exe' : 'soul-float',
);
const BIN = path.resolve(process.argv[2] || process.env.SOULFLOAT_BIN || DEFAULT_BIN);
const SERVER = path.join(PROJECT, 'mcp', 'server.mjs');
const EXPECTED = [
  'soul_float_status',
  'soul_float_actions',
  'soul_float_config_get',
  'soul_float_config_validate',
  'soul_float_config_set',
  'soul_float_config_reset',
  'soul_float_run',
];

let checks = 0;
let failed = 0;

function ok(condition, message, detail) {
  checks += 1;
  if (condition) {
    console.log(`ok ${checks} - ${message}`);
    return;
  }
  failed += 1;
  console.error(`not ok ${checks} - ${message}`);
  if (detail !== undefined) {
    console.error(`  ${typeof detail === 'string' ? detail : JSON.stringify(detail)}`);
  }
}

function stringEnv(value) {
  return Object.fromEntries(
    Object.entries(value).filter((entry) => typeof entry[1] === 'string'),
  );
}

function resultText(result) {
  const content = Array.isArray(result?.content) ? result.content : [];
  const block = content.find((item) => item?.type === 'text');
  return typeof block?.text === 'string' ? block.text : '';
}

function resultJson(result) {
  const text = resultText(result);
  try {
    return { text, json: JSON.parse(text) };
  } catch {
    return { text, json: null };
  }
}

async function connect(env) {
  const client = new Client({ name: 'soul-float-check', version: '1.0.0' });
  const transport = new StdioClientTransport({
    command: process.execPath,
    args: [SERVER],
    cwd: PROJECT,
    env: stringEnv(env),
    stderr: 'inherit',
  });
  await client.connect(transport);
  return client;
}

async function call(client, name, args = {}) {
  const result = await client.callTool({ name, arguments: args });
  return { result, ...resultJson(result) };
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-float-mcp-'));
const dirs = {
  home: path.join(tmp, 'home'),
  config: path.join(tmp, 'config'),
  state: path.join(tmp, 'state'),
  dsh: path.join(tmp, 'dsh'),
  claude: path.join(tmp, 'claude'),
  codex: path.join(tmp, 'codex'),
};
for (const dir of Object.values(dirs)) fs.mkdirSync(dir, { recursive: true });

const env = {
  ...process.env,
  HOME: dirs.home,
  USERPROFILE: dirs.home,
  SOULFLOAT_BIN: BIN,
  SOULFLOAT_CONFIG_DIR: dirs.config,
  SOULFLOAT_STATE_DIR: dirs.state,
  SOULFLOAT_DSH_DIR: dirs.dsh,
  CLAUDE_CONFIG_DIR: dirs.claude,
  CODEX_HOME: dirs.codex,
};

const list = spawnSync(process.execPath, [SERVER, '--list'], {
  cwd: PROJECT,
  env: stringEnv(env),
  encoding: 'utf8',
  timeout: 30000,
});
let listed = null;
try {
  listed = JSON.parse(list.stdout);
} catch {}
const listedNames = Array.isArray(listed) ? listed.map((tool) => tool.name) : [];
ok(
  list.status === 0
    && Array.isArray(listed)
    && listed.length === EXPECTED.length
    && EXPECTED.every((name) => listedNames.includes(name))
    && listed.every((tool) => typeof tool.description === 'string' && tool.description.trim()),
  `--list 返回全部 ${EXPECTED.length} 个工具`,
  { status: list.status, names: listedNames, stderr: list.stderr, stdout: list.stdout },
);

let client = null;
let missing = null;
try {
  if (!fs.existsSync(BIN)) {
    ok(false, '找到可用的 soul-float 二进制', BIN);
  } else {
    client = await connect(env);
    ok(true, 'MCP stdio 连接和 initialize 成功');

    const tools = await client.listTools();
    const names = (tools.tools || []).map((tool) => tool.name);
    const schema = (name) => (tools.tools || []).find((tool) => tool.name === name)?.inputSchema;
    const validateSchema = schema('soul_float_config_validate');
    const runSchema = schema('soul_float_run');
    ok(
      tools.tools?.length === EXPECTED.length
        && EXPECTED.every((name) => names.includes(name))
        && schema('soul_float_status')?.type === 'object'
        && Array.isArray(validateSchema?.required) && validateSchema.required.includes('config')
        && Array.isArray(runSchema?.required) && runSchema.required.includes('id'),
      'tools/list 的工具与参数必填项正确',
      { names, validateSchema, runSchema },
    );

    const status = await call(client, 'soul_float_status');
    ok(
      !status.result.isError
        && status.json?.version === 1
        && status.json?.ok === true
        && String(status.json?.data?.config_path || '').startsWith(dirs.config)
        && status.json?.data?.actions === 83,
      'soul_float_status 经 CLI 返回临时配置路径和动作数',
      status,
    );

    const actions = await call(client, 'soul_float_actions');
    ok(
      !actions.result.isError && Array.isArray(actions.json?.data) && actions.json.data.length === 83,
      'soul_float_actions 返回 83 个动作',
      { text: actions.text.slice(0, 300), isError: actions.result.isError },
    );

    const before = await call(client, 'soul_float_config_get');
    const cfg = before.json?.data;
    ok(
      !before.result.isError
        && cfg?.version === 2
        && cfg?.buttons?.length === 8,
      'soul_float_config_get 返回默认配置',
      { text: before.text.slice(0, 300), isError: before.result.isError },
    );

    const valid = await call(client, 'soul_float_config_validate', { config: cfg });
    ok(!valid.result.isError && valid.json?.ok === true, 'soul_float_config_validate 接受合法配置', valid);

    const invalidConfig = { ...cfg, cols: 99 };
    const invalid = await call(client, 'soul_float_config_validate', { config: invalidConfig });
    ok(
      invalid.result.isError === true && invalid.json?.ok === false,
      'soul_float_config_validate 拒绝非法配置并把失败放在结果里',
      invalid,
    );

    const changed = { ...cfg, theme: 'dark', cols: 2 };
    const saved = await call(client, 'soul_float_config_set', { config: changed });
    const configFile = path.join(dirs.config, 'config.json');
    const onDisk = fs.existsSync(configFile)
      ? JSON.parse(fs.readFileSync(configFile, 'utf8'))
      : null;
    const after = await call(client, 'soul_float_config_get');
    ok(
      !saved.result.isError
        && saved.json?.data?.saved === true
        && onDisk?.theme === 'dark'
        && onDisk?.cols === 2
        && after.json?.data?.theme === 'dark'
        && after.json?.data?.cols === 2,
      'soul_float_config_set 写入临时配置并通过 CLI 读回',
      { saved, onDisk, after },
    );

    const reset = await call(client, 'soul_float_config_reset');
    const resetRead = await call(client, 'soul_float_config_get');
    ok(
      !reset.result.isError
        && resetRead.json?.data?.cols === 1
        && resetRead.json?.data?.buttons?.length === 8,
      'soul_float_config_reset 回到默认配置',
      { reset, resetRead },
    );

    const badRun = await call(client, 'soul_float_run', { id: 'definitely-not-a-real-action' });
    const stillAlive = await call(client, 'soul_float_status');
    ok(
      badRun.result.isError === true
        && typeof badRun.json?.error === 'string'
        && badRun.json.error.length > 0
        && !stillAlive.result.isError,
      '工具执行失败返回 isError，服务还能继续调用',
      { badRun, stillAlive },
    );

    await client.close();
    client = null;

    const missingEnv = {
      ...env,
      SOULFLOAT_BIN: path.join(tmp, 'no-such-soul-float'),
    };
    missing = await connect(missingEnv);
    const missingCall = await call(missing, 'soul_float_status');
    ok(
      missingCall.result.isError === true
        && /找不到|soul-float/.test(missingCall.text),
      '缺少二进制时工具明确返回错误',
      missingCall,
    );
  }
} catch (error) {
  ok(false, 'MCP 检查执行', String(error?.stack || error));
} finally {
  if (client) await client.close().catch(() => {});
  if (missing) await missing.close().catch(() => {});
  fs.rmSync(tmp, { recursive: true, force: true });
}

console.log(`\n${checks - failed}/${checks} 通过`);
process.exit(failed ? 1 : 0);
