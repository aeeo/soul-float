#!/usr/bin/env node
/**
 * 无 GUI 冒烟：CLI、JSON 形状、配置校验、原子写与备份、退出码。
 *
 * 全程用临时 SOULFLOAT_CONFIG_DIR，不碰真实用户配置；不执行任何真实动作
 * （只拿一个不存在的动作 id 试错误路径），不开窗口、不动系统设置。
 *
 * 运行：node scripts/smoke.mjs
 * 可选：SOULFLOAT_BIN=/abs/path/to/soul-float
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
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
// 直接跑时取最近写入的产物，避免刚改完代码却测了旧的 release；
// npm run check 会用 SOULFLOAT_BIN 显式指定它刚构建的 debug 二进制
const NEWEST = CANDIDATES
  .filter((p) => fs.existsSync(p))
  .map((p) => ({ path: p, mtime: fs.statSync(p).mtimeMs }))
  .sort((a, b) => b.mtime - a.mtime)[0]?.path;
const BIN = process.env.SOULFLOAT_BIN || NEWEST;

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

function run(args, input) {
  return spawnSync(BIN, args, {
    encoding: 'utf8',
    input,
    env: {
      ...process.env,
      // 除了产品自己的状态目录，把 HOME 与 Claude / Codex 配置目录也隔离掉，
      // 否则 --agents-status 会读这台机器上真实的 hook 配置
      HOME,
      USERPROFILE: HOME,
      CLAUDE_CONFIG_DIR: path.join(HOME, '.claude'),
      CODEX_HOME: path.join(HOME, '.codex'),
      SOULFLOAT_CONFIG_DIR: HOME,
      // 状态目录与 DSH 缓存同理：不读真实用户数据，失败详情也不会写进测试日志
      SOULFLOAT_STATE_DIR: path.join(HOME, 'state'),
      SOULFLOAT_DSH_DIR: path.join(HOME, '.dsh'),
    },
    timeout: 30000,
  });
}

/** 解析 stdout；顺便证明「stdout 只有 JSON，没有夹带日志」。 */
function json(result, label) {
  try {
    return JSON.parse(result.stdout);
  } catch (error) {
    ok(false, `${label} 输出不是纯 JSON`, { stdout: result.stdout, stderr: result.stderr, error: String(error) });
    return null;
  }
}

function envelope(result, label) {
  const body = json(result, label);
  if (!body) return null;
  ok(body.version === 1, `${label} 带 version=1`, body);
  ok(typeof body.ok === 'boolean', `${label} 带 ok 布尔字段`, body);
  return body;
}

function backups() {
  return fs.readdirSync(HOME).filter((n) => n.startsWith('config.') && n.endsWith('.json.bak'));
}

function baseConfig(extra = {}) {
  return {
    version: 2,
    theme: 'auto',
    mode: 'pc',
    motion: true,
    size: 'md',
    cols: 1,
    buttons: [
      { id: 'maximize' }, { id: 'minimize' }, { id: 'close' }, { id: 'esc' }, { id: 'home' }, { id: 'end' },
      { id: 'copy' }, { id: 'paste' }, { id: 'volUp' }, { id: 'lock' },
    ],
    extras: [],
    ...extra,
  };
}

if (!BIN || !fs.existsSync(BIN)) {
  console.error(`找不到二进制；先跑 cargo build --release --manifest-path src-tauri/Cargo.toml`);
  process.exit(1);
}

const HOME = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-float-smoke-'));
process.on('exit', () => {
  fs.rmSync(HOME, { recursive: true, force: true });
});

/* ---------------- 状态与动作目录 ---------------- */

const status = run(['--status']);
const sBody = envelope(status, '--status');
ok(status.status === 0, '--status 退出码 0', status.stderr);
if (sBody && sBody.ok) {
  const d = sBody.data;
  ok(typeof d.platform === 'string' && d.platform.length > 0, '--status 报告平台', d.platform);
  ok(d.actions === 83, '--status 报告 83 个动作', d.actions);
  ok(Array.isArray(d.categories) && d.categories.length === 9, '--status 报告 9 个分类', d.categories);
  ok(Array.isArray(d.unsupported), '--status 报告本平台不支持的动作列表', d.unsupported);
  ok(typeof d.permission_granted === 'boolean', '--status 报告辅助功能权限', d.permission_granted);
  ok(d.source === 'default', '没有配置文件时 source=default', d.source);
  ok(d.config_path.startsWith(HOME), '配置路径落在临时目录，不碰真实用户配置', d.config_path);
  ok(Array.isArray(d.issues) && d.issues.length === 0, '默认配置没有遗留问题', d.issues);
}

const actions = run(['--actions']);
const aBody = envelope(actions, '--actions');
ok(actions.status === 0, '--actions 退出码 0', actions.stderr);
if (aBody && aBody.ok) {
  const list = aBody.data;
  ok(Array.isArray(list) && list.length === 83, '--actions 返回 83 条', Array.isArray(list) ? list.length : list);
  const ids = list.map((a) => a.id);
  ok(new Set(ids).size === ids.length, '动作 id 不重复');
  ok(list.every((a) => typeof a.label === 'string' && a.label.length > 0), '每个动作都有中文标签');
  const cats = [...new Set(list.map((a) => a.category))];
  ok(cats.length === 9, '动作目录覆盖 9 个分类', cats);
  if (sBody && sBody.ok) {
    const same = cats.slice().sort().join() === sBody.data.categories.slice().sort().join();
    ok(same, '--actions 与 --status 的分类一致');
  }
  ok(list.some((a) => a.id === 'runApp'), '包含自定义动作 runApp');
  ok(list.some((a) => a.id === 'hotkey'), '包含自定义动作 hotkey');
  ok(list.some((a) => a.id === 'quitApp') && list.some((a) => a.id === 'selectAll'),
    '包含「退出应用」（⌘Q）与「全选」');
}

/* ---------------- 默认配置 ---------------- */

const get0 = run(['--config-get']);
const g0 = envelope(get0, '--config-get');
if (g0 && g0.ok) {
  const c = g0.data;
  ok(c.version === 2 && c.cols === 1, '默认配置：v2、1 列', c);
  ok(c.size === 'md', '默认配置：标准档按键大小', c.size);
  ok(c.auto_hide === false, '默认关闭自动隐藏', c);
  ok(c.theme === 'auto' && c.mode === 'pc' && c.motion === true, '默认配置：跟随系统、电脑模式、动效开', c);
  ok(Array.isArray(c.buttons) && c.buttons.length === 8, '默认配置：精简到 8 个常用项', c.buttons);
  ok(c.defaults_rev === 3, '默认配置：defaults_rev=3', c.defaults_rev);
  ok(c.buttons[0].id === 'quitApp' && c.buttons[1].id === 'minimize' && c.buttons[2].id === 'maximize',
    '默认配置：单列时从上到下是退出 / 最小化 / 最大化', c.buttons.slice(0, 3));
  ok(['quitApp', 'minimize', 'maximize', 'close', 'copy', 'paste', 'screenshot', 'lock']
    .every((id) => c.buttons.some((b) => b.id === id)),
    '默认配置：退出 / 最小 / 最大 / 关闭 + 复制 / 粘贴 + 截屏 / 锁屏', c.buttons);
  ok(Array.isArray(c.extras) && c.extras.length === 0, '默认配置：没有自定义项', c.extras);
}

/* ---------------- 校验：合法与非法 ---------------- */

const valid = run(['--config-validate'], JSON.stringify(baseConfig()));
const vBody = envelope(valid, '--config-validate 合法');
ok(valid.status === 0 && vBody && vBody.ok === true, '合法配置通过校验', valid.stdout);

const bad = [
  ['theme 非法', baseConfig({ theme: 'nope' })],
  ['cols 太大', baseConfig({ cols: 9 })],
  ['cols 为 0', baseConfig({ cols: 0 })],
  ['未知动作', baseConfig({ buttons: [{ id: 'maximize' }, { id: 'nope' }] })],
  ['按钮重复', baseConfig({ buttons: [{ id: 'maximize' }, { id: 'maximize' }] })],
  ['自定义动作缺参数', baseConfig({ buttons: [{ id: 'runApp' }] })],
  ['普通动作多带参数', baseConfig({ buttons: [{ id: 'maximize', arg: 'x' }] })],
  ['version 不对', baseConfig({ version: 1 })],
  ['组合键缺主键', baseConfig({ buttons: [{ id: 'hotkey', arg: 'Ctrl+Shift' }] })],
  ['组合键主键不认识', baseConfig({ buttons: [{ id: 'hotkey', arg: 'Ctrl+F13' }] })],
  ['extras 放了内置动作', baseConfig({ extras: [{ id: 'copy' }] })],
  ['名称是空白', baseConfig({ buttons: [{ id: 'copy', label: '   ' }] })],
];
for (const [label, cfg] of bad) {
  const r = run(['--config-validate'], JSON.stringify(cfg));
  const body = envelope(r, `--config-validate ${label}`);
  ok(r.status === 1 && body && body.ok === false && typeof body.error === 'string' && body.error.length > 0,
    `非法配置被拒绝：${label}`, { status: r.status, stdout: r.stdout });
}

/* ---------------- 写入、读回、备份、权限 ---------------- */

const custom = baseConfig({
  theme: 'dark',
  mode: 'touch',
  auto_hide: true,
  show_names: false,
  motion: false,
  size: 'lg',
  cols: 3,
  buttons: [
    { id: 'lock' }, { id: 'maximize' }, { id: 'runApp', arg: 'Safari' },
    { id: 'hotkey', arg: 'Ctrl+Shift+T', label: '重开标签' },
  ],
  extras: [{ id: 'runScript', arg: '~/bin/a.sh' }],
});

const set1 = run(['--config-set'], JSON.stringify(custom));
const s1 = envelope(set1, '--config-set');
ok(set1.status === 0 && s1 && s1.ok === true && s1.data.saved === true, '第一次写入成功', set1.stdout);
ok(backups().length === 0, '没有旧文件时不产生备份', backups());

const get1 = run(['--config-get']);
const g1 = envelope(get1, '--config-get 写入后');
if (g1 && g1.ok) {
  const c = g1.data;
  ok(c.theme === 'dark' && c.mode === 'touch' && c.motion === false, '读回：主题、模式、动效', c);
  ok(c.auto_hide === true && c.show_names === false, '读回：自动隐藏与独立名称设置', c);
  ok(c.cols === 3, '读回：列数', c.cols);
  ok(c.size === 'lg', '读回：按键大小档位', c.size);
  ok(c.buttons.length === 4 && c.buttons[0].id === 'lock', '读回：按钮顺序保持', c.buttons);
  ok(c.buttons[2].id === 'runApp' && c.buttons[2].arg === 'Safari', '读回：固定 App 带参数', c.buttons[2]);
  ok(c.buttons[3].id === 'hotkey' && c.buttons[3].arg === 'Ctrl+Shift+T' && c.buttons[3].label === '重开标签', '读回：自定义快捷键带名称', c.buttons[3]);
  ok(c.extras.length === 1 && c.extras[0].id === 'runScript', '读回：「更多」里的自定义项', c.extras);
}

const status1 = run(['--status']);
const st1 = envelope(status1, '--status 写入后');
ok(st1 && st1.ok && st1.data.source === 'file', '写入后 source=file', st1 && st1.data.source);

const set2 = run(['--config-set'], JSON.stringify(baseConfig({ theme: 'light' })));
ok(set2.status === 0, '第二次写入成功', set2.stdout);
ok(backups().length === 1, '覆盖已有配置时留下 1 份备份', backups());

const setBad = run(['--config-set'], JSON.stringify(baseConfig({ cols: 99 })));
ok(setBad.status === 1, '非法配置写入被拒绝', setBad.stdout);
ok(backups().length === 1, '校验失败不产生备份', backups());

const stillLight = run(['--config-get']);
const sc = envelope(stillLight, '--config-get 非法写入后');
ok(sc && sc.ok && sc.data.theme === 'light', '非法写入不破坏已有配置', sc && sc.data.theme);

if (process.platform === 'darwin') {
  const mode = fs.statSync(path.join(HOME, 'config.json')).mode & 0o777;
  ok(mode === 0o600, '配置文件权限 0600', mode.toString(8));
}

const reset = run(['--config-reset']);
const rs = envelope(reset, '--config-reset');
ok(reset.status === 0 && rs && rs.ok === true, '--config-reset 成功', reset.stdout);
const afterReset = run(['--config-get']);
const ar = envelope(afterReset, '--config-get 重置后');
ok(ar && ar.ok && ar.data.cols === 1 && ar.data.buttons.length === 8, '重置回到默认配置（8 项）', ar && ar.data);

/* ---------------- v1（悬浮球版）配置迁移 ---------------- */

const v1 = {
  version: 1, layout: 'row', gridCols: 3, direction: 'auto', defaultExpanded: false,
  buttons: [{ id: 'maximize' }, { id: 'ghost' }, { id: 'openUrl', arg: 'https://example.com' }],
  ball: { x: 0, y: 0 },
};
const v1Text = JSON.stringify(v1);
fs.writeFileSync(path.join(HOME, 'config.json'), v1Text);
const mig = envelope(run(['--status']), '--status v1 迁移');
ok(mig && mig.ok && mig.data.source === 'migrated', 'v1 配置读入时标记 source=migrated', mig && mig.data.source);
ok(mig && mig.ok && mig.data.config.version === 2 && mig.data.config.buttons.length === 2, '迁移：升到 v2，只留合法的 2 个按钮', mig && mig.data.config);
ok(mig && mig.ok && mig.data.issues.length > 0, '迁移：把「已迁移」告诉用户，不静默', mig && mig.data.issues);
ok(fs.readFileSync(path.join(HOME, 'config.json'), 'utf8') === v1Text, '迁移：读入不改动磁盘上的原文件');

/* ---------------- 老默认条：读入时换成精简后的 8 项 ---------------- */

const legacyButtons = [
  'maximize', 'leftHalf', 'rightHalf', 'minimize', 'close', 'esc', 'home', 'end', 'pgUp', 'pgDn',
  'enter', 'copy', 'paste', 'undo', 'volUp', 'volDown', 'mute', 'screenshot', 'lock',
  'desktop',
].map((id) => ({ id }));
const legacyText = JSON.stringify(baseConfig({ buttons: legacyButtons }));
fs.writeFileSync(path.join(HOME, 'config.json'), legacyText);
const leg = envelope(run(['--config-get']), '--config-get 老默认条升级');
ok(leg && leg.ok && leg.data.defaults_rev === 3, '老默认条：读入后标成 defaults_rev=3', leg && leg.data.defaults_rev);
ok(leg && leg.ok && leg.data.buttons.slice(0, 3).map((b) => b.id).join() === 'quitApp,minimize,maximize',
  '老默认条：窗口控制换成 退出 / 最小化 / 最大化', leg && leg.data.buttons.slice(0, 3));
ok(leg && leg.ok && leg.data.buttons.length === 9 && leg.data.buttons[8].id === 'desktop',
  '老默认条：精简到 8 项，追加的「桌面」保留在第 9 位', leg && leg.data.buttons.length);
ok(fs.readFileSync(path.join(HOME, 'config.json'), 'utf8') === legacyText, '老默认条：读入不改动磁盘上的原文件');

/* ---------------- 错误路径与帮助 ---------------- */

// 用不存在的 id：无论有没有辅助功能权限都只会报错，不会真的动系统。
const runUnknown = run(['--run', 'definitely-not-an-action']);
const ru = envelope(runUnknown, '--run 未知动作');
ok(runUnknown.status === 1 && ru && ru.ok === false && typeof ru.error === 'string' && ru.error.length > 0,
  '未知动作报错且退出码 1', { status: runUnknown.status, stdout: runUnknown.stdout });

// 入参校验发生在真正执行之前，所以下面几条都不会动系统
const runHkBad = run(['--run', 'hotkey', 'Ctrl+Shift']);
const hb = envelope(runHkBad, '--run hotkey 缺主键');
ok(runHkBad.status === 1 && hb && hb.ok === false && String(hb.error).includes('缺少主键'),
  '组合键缺主键被拒绝', runHkBad.stdout);
const runHkUnk = run(['--run', 'hotkey', 'Ctrl+F13']);
const hu = envelope(runHkUnk, '--run hotkey 不认识的键');
ok(runHkUnk.status === 1 && hu && hu.ok === false && String(hu.error).includes('不认识'),
  '不认识的按键被拒绝', runHkUnk.stdout);

const runBadArg = run(['--run', 'maximize', '多余的参数']);
const ba = envelope(runBadArg, '--run 普通动作带参数');
ok(runBadArg.status === 1 && ba && ba.ok === false && String(ba.error).includes('不接受参数'),
  '普通动作带参数被拒绝', runBadArg.stdout);

const runNoArg = run(['--run', 'runApp']);
const na = envelope(runNoArg, '--run 自定义动作缺参数');
ok(runNoArg.status === 1 && na && na.ok === false && String(na.error).includes('需要参数'),
  '自定义动作缺参数被拒绝', runNoArg.stdout);

const runLong = run(['--run', 'typeText', 'x'.repeat(5000)]);
const la = envelope(runLong, '--run 参数超长');
ok(runLong.status === 1 && la && la.ok === false && String(la.error).includes('超过'),
  '超长参数被拒绝（不会把 5000 个字符注入出去）', runLong.stdout);

/* ---------------- 窗口与 Agents 数据面（只读，不动任何真实窗口） ---------------- */

const wins = run(['--windows']);
const wb = envelope(wins, '--windows');
ok(wins.status === 0 && wb && wb.ok === true && Array.isArray(wb.data), '--windows 返回窗口数组', wins.stdout);
if (wb && Array.isArray(wb.data)) {
  const bad = wb.data.find((w) => typeof w.id !== 'string' || !w.id
    || typeof w.app !== 'string' || typeof w.title !== 'string'
    || typeof w.minimized !== 'boolean' || typeof w.focused !== 'boolean');
  ok(!bad, '每个窗口都有 id / 应用名 / 标题 / 最小化 / 焦点字段', bad);
  // macOS 的 focused 按「前台应用」算：同一应用多扇窗会都标 true，但只能有一个应用
  const focusedPids = new Set(wb.data.filter((w) => w.focused).map((w) => w.pid));
  ok(focusedPids.size <= 1, '最多只有一个应用被标记为当前焦点', [...focusedPids]);
}

const sessions = run(['--agents-sessions']);
const sb = envelope(sessions, '--agents-sessions');
ok(sessions.status === 0 && sb && sb.ok === true && Array.isArray(sb.data),
  '--agents-sessions 返回会话数组', sessions.stdout);

const hooks = run(['--agents-status']);
const hb2 = envelope(hooks, '--agents-status');
ok(hooks.status === 0 && hb2 && Array.isArray(hb2.data.installed), '--agents-status 报告 hook 接入情况', hooks.stdout);
if (hb2 && Array.isArray(hb2.data.installed)) {
  ok(hb2.data.installed.every((d) => typeof d.stale === 'boolean'),
    '接入情况带 stale 字段（装上了但指向旧路径要能看出来）', hb2.data.installed);
  ok(typeof hb2.data.disabled === 'boolean' && typeof hb2.data.stateDir === 'string',
    '--agents-status 报告关闭标记与状态目录', hb2.data);
}

// 不存在的句柄只走错误路径，不会动任何窗口
const badHandle = run(['--window-focus', '0x1']);
const bh = envelope(badHandle, '--window-focus 不存在的窗口');
ok(badHandle.status === 1 && bh && bh.ok === false && String(bh.error).length > 0,
  '切不存在的窗口明确报错', badHandle.stdout);
const badMin = run(['--window-minimize', 'not-a-handle']);
const bm = envelope(badMin, '--window-minimize 非法句柄');
ok(badMin.status === 1 && bm && bm.ok === false && /句柄|标识/.test(String(bm.error)),
  '非法窗口句柄被拒绝', badMin.stdout);

const help = run(['--help']);
ok(help.status === 0, '--help 退出码 0', help.stderr);
ok(help.stdout.includes('--status') && help.stdout.includes('--config-set'), '--help 列出主要命令', help.stdout);
ok(help.stdout.includes('--windows') && help.stdout.includes('--agents-sessions'),
  '--help 列出窗口与会话命令', help.stdout);

console.log(`\n${checks - failed}/${checks} 通过`);
process.exit(failed ? 1 : 0);
