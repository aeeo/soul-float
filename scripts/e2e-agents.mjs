#!/usr/bin/env node
/**
 * Agents 端到端：真装 hook → 真跑事件接收 → 真 poll → 真清理。
 *
 * 不打开窗口，不碰真实用户目录：HOME、状态目录、Claude / Codex 配置和 DSH 缓存
 * 全部指向本次临时目录。只读真实的 DSH 缓存格式（在临时目录里造一份）。
 *
 * 用法：node scripts/e2e-agents.mjs [exe]
 * 默认 exe 为 src-tauri/target/debug/soul-float(.exe)，也可用 SOULFLOAT_BIN 指定。
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import { DatabaseSync } from 'node:sqlite';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
let EXE = path.resolve(
  process.argv[2] || process.env.SOULFLOAT_BIN || path.join(
    PROJECT,
    'src-tauri',
    'target',
    'debug',
    process.platform === 'win32' ? 'soul-float.exe' : 'soul-float',
  ),
);
if (process.platform === 'win32' && !path.extname(EXE)) EXE += '.exe';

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

const sleep = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

function filesUnder(root, predicate, out = []) {
  if (!fs.existsSync(root)) return out;
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    const full = path.join(root, entry.name);
    if (entry.isDirectory()) filesUnder(full, predicate, out);
    else if (predicate(full)) out.push(full);
  }
  return out;
}

function hookList(root) {
  const groups = [];
  for (const list of Object.values(root?.hooks || {})) {
    if (!Array.isArray(list)) continue;
    for (const group of list) {
      if (Array.isArray(group?.hooks)) groups.push(...group.hooks);
    }
  }
  return groups;
}

function ourCommands(root) {
  return hookList(root)
    .filter((hook) => String(hook?.command || '').includes('--agents-event'))
    .map((hook) => String(hook.command));
}

function replaceHookExecutable(file, nextExe) {
  const config = JSON.parse(fs.readFileSync(file, 'utf8'));
  for (const hook of hookList(config)) {
    if (!String(hook?.command || '').includes('--agents-event')) continue;
    const quote = hook.command[0];
    if (quote !== '"' && quote !== "'") continue;
    const end = hook.command.indexOf(quote, 1);
    if (end > 0) hook.command = `${quote}${nextExe}${quote}${hook.command.slice(end + 1)}`;
  }
  fs.writeFileSync(file, JSON.stringify(config, null, 2), 'utf8');
}

if (!fs.existsSync(EXE)) {
  console.error(`找不到 soul-float 二进制：${EXE}`);
  console.error('先跑 cargo build --manifest-path src-tauri/Cargo.toml，或设置 SOULFLOAT_BIN');
  process.exit(1);
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'soulfloat-e2e-'));
const home = path.join(tmp, 'home');
const state = path.join(tmp, 'state');
const configDir = path.join(tmp, 'config');
const dshDir = path.join(tmp, 'dsh');
const claudeDir = path.join(home, '.claude');
const codexDir = path.join(home, '.codex');
for (const dir of [home, state, configDir, claudeDir, codexDir]) {
  fs.mkdirSync(dir, { recursive: true });
}
process.on('exit', () => fs.rmSync(tmp, { recursive: true, force: true }));

const env = {
  ...process.env,
  HOME: home,
  USERPROFILE: home,
  SOULFLOAT_CONFIG_DIR: configDir,
  SOULFLOAT_STATE_DIR: state,
  SOULFLOAT_DSH_DIR: dshDir,
  CLAUDE_CONFIG_DIR: claudeDir,
  CODEX_HOME: codexDir,
};

function run(args, input) {
  return spawnSync(EXE, args, {
    input,
    env,
    encoding: 'utf8',
    timeout: 60000,
    maxBuffer: 16 * 1024 * 1024,
  });
}

function report(...args) {
  const result = run(args);
  try {
    return { code: result.status, body: JSON.parse(result.stdout) };
  } catch {
    return {
      code: result.status,
      body: { raw: result.stdout, stderr: result.stderr },
    };
  }
}

const claude = path.join(claudeDir, 'settings.json');
const codex = path.join(codexDir, 'hooks.json');
const agents = path.join(state, 'agents.json');
const events = path.join(state, 'agents', 'events');
const eventFiles = () => (fs.existsSync(events)
  ? fs.readdirSync(events).filter((name) => name.endsWith('.evt')).sort()
  : []);

// 0. 预置：别人已经装了一份 hook，旁边还有别的键，必须原样保留
fs.writeFileSync(
  claude,
  JSON.stringify(
    {
      theme: 'dark',
      hooks: {
        UserPromptSubmit: [
          { matcher: '', hooks: [{ type: 'command', command: 'echo keep' }] },
        ],
      },
    },
    null,
    2,
  ),
  'utf8',
);
fs.writeFileSync(
  codex,
  JSON.stringify(
    { hooks: { Stop: [{ hooks: [{ type: 'command', command: 'echo keep' }] }] } },
    null,
    2,
  ),
  'utf8',
);
const originalClaudeText = fs.readFileSync(claude, 'utf8');

// 1. 安装
let r = report('--agents-install');
ok(r.code === 0 && r.body.ok === true, '安装返回 ok', r.body);
const installData = r.body.data || [];
ok(
  JSON.stringify(installData.map((item) => item.source)) === JSON.stringify(['claude', 'codex']),
  'claude+codex 都装了',
  installData,
);
const installBackups = filesUnder(home, (file) => file.endsWith('.bak'));
ok(
  installData.every((item) => typeof item.backup === 'string' && fs.existsSync(item.backup))
    && installBackups.length >= 2,
  '安装修改已有配置时先留备份',
  { backups: installData.map((item) => item.backup), files: installBackups },
);
let saved = JSON.parse(fs.readFileSync(claude, 'utf8'));
ok(saved.theme === 'dark', '别的键没被踩掉', saved.theme);
ok(
  JSON.stringify(saved.hooks?.UserPromptSubmit || []).includes('echo keep'),
  '别人已有的 hook 还在',
  saved.hooks?.UserPromptSubmit,
);
ok(Object.keys(saved.hooks || {}).length === 7, '我们的事件齐全 7 个', Object.keys(saved.hooks || {}));
const installedCommands = hookList(saved).filter(
  (hook) => String(hook?.command || '').includes('--agents-event'),
);
ok(
  installedCommands.length === 7
    && installedCommands.every((hook) => hook.command.includes(EXE)),
  'hooks 都带 --agents-event 且指向当前可执行文件',
  installedCommands.map((hook) => hook.command),
);
ok(
  !fs.readFileSync(claude, 'utf8').includes('--agents-event {source}'),
  '代码里没有原始引号残留',
);

// 2. 幂等：再装一次文本不变
const beforeSecondInstall = fs.readFileSync(claude);
r = report('--agents-install');
ok(r.code === 0 && r.body.ok === true, '二次安装 ok');
ok(fs.readFileSync(claude).equals(beforeSecondInstall), '二次安装文本不变');

// 3. 真跑 hook 脚本（claude 待批准）
const permissionPayload = JSON.stringify({
  session_id: 'e2e-1',
  cwd: state,
  tool_name: 'Bash',
  tool_input: { command: 'ls' },
});
r = run(['--agents-event', 'claude', 'PermissionRequest'], permissionPayload);
ok(r.status === 0, 'hook 脚本退出码 0', r.stderr);
let evts = eventFiles();
ok(evts.length === 1, '落了一个事件文件', fs.existsSync(events) ? fs.readdirSync(events) : 'no dir');
ok(Boolean(evts[0] && /^\d{13}-/.test(evts[0])), '事件文件名合规', evts[0]);
ok(
  evts.length === 1 && ['e2e-1', 'Bash'].every((text) => fs.readFileSync(path.join(events, evts[0]), 'utf8').includes(text)),
  'stdin 被完整落盘',
);

// 4. 再跑一句提示词
const promptPayload = JSON.stringify({
  session_id: 'e2e-1',
  cwd: state,
  prompt: '整理右侧快捷条的设置页文案',
});
r = run(['--agents-event', 'claude', 'UserPromptSubmit'], promptPayload);
ok(r.status === 0, '第二个 hook 脚本退出码 0', r.stderr);
evts = eventFiles();
ok(evts.length === 2, '两个事件按时间排序', evts);

// 5. 读侧：一次 poll 收敛
r = report('--agents-poll');
ok(r.code === 0 && r.body.ok === true, 'poll 返回 ok', r.body);
let agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
ok(agentsFile.schemaVersion === 1, '状态文件 schemaVersion=1');
let sessions = agentsFile.sessions || [];
ok(sessions.length === 1, '收敛成一条会话', sessions);
let session = sessions[0];
ok(session?.id === 'claude:e2e-1', 'id=claude:e2e-1');
ok(session?.state === 'working', '状态是 working（最后事件是提示词）', session);
ok(session?.title === '整理右侧快捷条的设置页文案', '标题来自提示词', session?.title);
ok(path.basename(session?.cwd || '') === 'state', 'cwd 记下来了');
ok((session?.updatedAt || 0) > 1_700_000_000_000, 'updatedAt 是毫秒');
ok(eventFiles().length === 0, '事件已被消费');
ok(filesUnder(state, (file) => file.endsWith('.tmp')).length === 0, '没有留 tmp');

// 6. 二次 poll 不重写文件
const stamp = fs.statSync(agents, { bigint: true }).mtimeNs;
sleep(20);
r = report('--agents-poll');
ok(fs.statSync(agents, { bigint: true }).mtimeNs === stamp, '二次 poll 无新事件也不重写');
ok(r.body?.data?.pendingEvents === 0, 'pending 为 0', r.body);

function put(source, name, sessionId, payload, stampMs = Date.now()) {
  fs.mkdirSync(events, { recursive: true });
  const file = path.join(events, `${String(stampMs).padStart(13, '0')}-${source}-${name}-ab12cd34.evt`);
  fs.writeFileSync(file, JSON.stringify({ session_id: sessionId, ...payload }), 'utf8');
}

// 7. 会话顺序按来源更新时间：waiting 不自动置顶
sleep(10);
const waitingAt = Date.now();
put('codex', 'PermissionRequest', 'e2e-2', { tool_name: 'apply_patch' }, waitingAt);
put('claude', 'UserPromptSubmit', 'e2e-1', { prompt: '第二轮' }, waitingAt + 10);
r = report('--agents-poll');
ok(r.code === 0 && r.body.ok === true, '两条会话 poll 返回 ok', r.body);
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
sessions = agentsFile.sessions;
ok(sessions.length === 2, '两条会话', sessions);
ok(
  sessions[0]?.id === 'claude:e2e-1' && sessions[0]?.state === 'working',
  '顺序只按更新时间，waiting 不插队',
  sessions,
);
ok(
  sessions[1]?.id === 'codex:e2e-2'
    && sessions[1]?.state === 'waiting'
    && sessions[1]?.detail === '等待批准：apply_patch',
  'waiting 带说明',
  sessions[1],
);
ok(sessions[1]?.agent === 'Codex', 'codex 显示名', sessions[1]);

// 8. 未知事件：已有会话保持原状态；新会话必须是 unknown，不是 done
put('claude', 'SomeNewEvent', 'e2e-1', { prompt: 'x' }, Date.now() + 10);
r = report('--agents-poll');
ok(r.code === 0 && r.body.ok === true, '未知事件 poll 仍 ok', r.body);
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
session = agentsFile.sessions.find((item) => item.id === 'claude:e2e-1');
ok(session?.state === 'working', '未知事件保持原状态', session);
put('claude', 'SomeNewEvent', 'e2e-unknown', { prompt: 'x' }, Date.now() + 20);
r = report('--agents-poll');
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
session = agentsFile.sessions.find((item) => item.id === 'claude:e2e-unknown');
ok(session?.state === 'unknown' && session?.state !== 'done', '新会话遇到未知事件落 unknown', session);

// 9. 坏事件文件：挪进 bad/，不影响别的
fs.mkdirSync(events, { recursive: true });
fs.writeFileSync(path.join(events, '0000000000001-claude-Broken-zzz.evt'), '{oops', 'utf8');
put('claude', 'Stop', 'e2e-1', {}, Date.now() + 20);
r = report('--agents-poll');
ok(r.code === 0 && r.body.ok === true, '坏事件后 poll 仍 ok', r.body);
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
session = agentsFile.sessions.find((item) => item.id === 'claude:e2e-1');
ok(session?.state === 'done', 'Stop 之后是 done', session);
const badEvents = fs.existsSync(path.join(events, 'bad'))
  ? fs.readdirSync(path.join(events, 'bad'))
  : [];
ok(badEvents.length === 1, '坏事件进了 bad/', badEvents);

// 10. 陈旧会话：working 超时降 unknown，waiting / done 不因时间乱变
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
for (const item of agentsFile.sessions) {
  item.updatedAt = Date.now() - 2 * 3600 * 1000;
}
fs.writeFileSync(agents, JSON.stringify(agentsFile), 'utf8');
put('codex', 'UserPromptSubmit', 'e2e-3', { prompt: '老的' });
put('codex', 'PermissionRequest', 'e2e-4', { tool_name: 'Bash' });
put('codex', 'Stop', 'e2e-5', {}, Date.now() - 2 * 3600 * 1000);
r = report('--agents-poll');
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
let byId = Object.fromEntries(agentsFile.sessions.map((item) => [item.id, item]));
ok(byId['claude:e2e-1']?.state === 'done', '陈旧的 done 保持 done', byId['claude:e2e-1']);
ok(byId['codex:e2e-2']?.state === 'waiting', 'waiting 不会超时', byId['codex:e2e-2']);
ok(byId['codex:e2e-3']?.state === 'working', '新鲜的 working', byId['codex:e2e-3']);
ok(byId['codex:e2e-4']?.state === 'waiting', '新鲜的 waiting', byId['codex:e2e-4']);
ok(byId['codex:e2e-5']?.state === 'done', 'done 不因时间降级', byId['codex:e2e-5']);

agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
for (const item of agentsFile.sessions) {
  if (item.id === 'claude:e2e-1') {
    item.state = 'working';
    item.updatedAt = Date.now() - 2 * 3600 * 1000;
  }
}
fs.writeFileSync(agents, JSON.stringify(agentsFile), 'utf8');
r = report('--agents-poll');
agentsFile = JSON.parse(fs.readFileSync(agents, 'utf8'));
session = agentsFile.sessions.find((item) => item.id === 'claude:e2e-1');
ok(session?.state === 'unknown', '陈旧的 working 降成 unknown', session);
ok(String(session?.detail || '').includes('30 分钟'), '降级写明原因', session);

// 11. 卸载：只删自己的，别人的 hook 与其他键都在
r = report('--agents-uninstall');
ok(r.code === 0 && r.body.ok === true, '卸载 ok', r.body);
const claudeLeft = JSON.parse(fs.readFileSync(claude, 'utf8'));
ok(claudeLeft.theme === 'dark', '卸载后 theme 还在');
ok(JSON.stringify(claudeLeft).includes('echo keep'), '卸载后别人的 hook 还在');
ok(ourCommands(claudeLeft).length === 0, '卸载后没有我们的 hook');
ok(
  hookList(JSON.parse(fs.readFileSync(codex, 'utf8'))).every(
    (hook) => !String(hook?.command || '').includes('--agents-event'),
  ),
  'codex 没我们的 hook',
);
ok(JSON.stringify(JSON.parse(fs.readFileSync(codex, 'utf8'))).includes('echo keep'), 'codex 别人 hook 还在');

// 12. 半截 JSON：装不进去就报错，绝不能把原文件清空
fs.writeFileSync(claude, '[', 'utf8');
r = report('--agents-install');
ok(r.code === 1 && r.body.ok === false, '坏配置返回错误', r.body);
ok(fs.readFileSync(claude, 'utf8') === '[', '坏配置没被清空');

// 13. status 能自检
fs.writeFileSync(claude, originalClaudeText, 'utf8');
report('--agents-install');
r = report('--agents-status');
let st = r.body.data || {};
ok(path.basename(st.agentsPath || '') === 'agents.json', 'status 报出路径', st);
ok((st.file?.sessions || []).length >= 2, 'status 报出两条会话', st);
const installed = Object.fromEntries((st.installed || []).map((item) => [item.source, item.events || []]));
ok(
  JSON.stringify(Object.keys(installed).sort()) === JSON.stringify(['claude', 'codex'])
    && Object.values(installed).every((items) => items.length > 0),
  'status 报安装态且两个来源都真装上事件',
  installed,
);

// 13b. stale：移到别的目录但文件还在不算坏；文件真的没了才算坏
const movedExe = path.join(tmp, process.platform === 'win32' ? 'moved-soul-float.exe' : 'moved-soul-float');
fs.copyFileSync(EXE, movedExe);
replaceHookExecutable(claude, movedExe);
r = report('--agents-status');
st = r.body.data || {};
let claudeStatus = (st.installed || []).find((item) => item.source === 'claude');
ok(claudeStatus?.stale === false, 'hook 换目录但文件还在，不算 stale', claudeStatus);
fs.rmSync(movedExe, { force: true });
r = report('--agents-status');
st = r.body.data || {};
claudeStatus = (st.installed || []).find((item) => item.source === 'claude');
ok(
  claudeStatus?.stale === true && String(claudeStatus?.problem || '').includes(movedExe),
  'hook 指向的可执行文件没了，标记 stale 并写明旧路径',
  claudeStatus,
);
r = report('--agents-install');
ok(r.code === 0 && r.body.ok === true, 'stale 后重新安装修复');
r = report('--agents-status');
st = r.body.data || {};
claudeStatus = (st.installed || []).find((item) => item.source === 'claude');
ok(claudeStatus?.stale === false, '修复后不再 stale', claudeStatus);

// 14. 彻底清理：我们新建的配置文件整份删掉，别人自带内容的只摘掉自己的 hook
fs.rmSync(claude, { force: true });
r = report('--agents-install');
ok(r.code === 0 && r.body.ok === true, '清理前新建安装 ok', r.body);
ok(fs.existsSync(claude), '新建的 claude 配置存在');
// 在隔离目录预置两份宿主历史，核对清理、重新接入都不删除宿主数据。
const transcript = path.join(claudeDir, 'projects', 'demo', 'old.jsonl');
fs.mkdirSync(path.dirname(transcript), { recursive: true });
fs.writeFileSync(transcript, JSON.stringify({ type: 'user', message: { content: '历史提示' } }));
const db = new DatabaseSync(path.join(codexDir, 'state_5.sqlite'));
db.exec("CREATE TABLE threads (id, name, title, cwd, updated_at_ms, updated_at, archived, thread_source);"
  + "INSERT INTO threads VALUES ('old', '', '历史标题', '', 1000, 1, 0, 'user')");
db.close();
function checkHistory(enabled, label) {
  const result = report('--agents-sessions');
  const rows = result.body.data;
  const ids = Array.isArray(rows) && rows.filter(row => row.history).map(row => row.id).sort();
  ok(result.code === 0 && result.body.ok && JSON.stringify(ids) === JSON.stringify(
    enabled ? ['claude:old', 'codex:old'] : [],
  ), label, result.body);
}
checkHistory(true, '清理前显示两个宿主的历史');
r = report('--agents-clean');
ok(r.code === 0 && r.body.ok === true, '清理 ok', r.body);
ok(
  (r.body.data?.sources || []).some((item) => item.deleted),
  '清理报告里写了删掉的文件',
  r.body.data,
);
ok(!fs.existsSync(claude), '只装了我们的 claude 配置被删掉');
ok(fs.existsSync(codex), '别人自带内容的 codex 配置还在');
ok(
  JSON.stringify(JSON.parse(fs.readFileSync(codex, 'utf8'))).includes('echo keep')
    && ourCommands(JSON.parse(fs.readFileSync(codex, 'utf8'))).length === 0,
  'codex 里别人的 hook 还在、我们的没了',
);
ok(!fs.existsSync(agents), '会话文件删了');
ok(!fs.existsSync(path.join(state, 'agents')), '事件目录删了');
ok(!fs.existsSync(path.join(state, 'install.json')), '安装记录删了');
ok(filesUnder(home, (file) => file.endsWith('.bak')).length === 0, '备份都删了');

r = report('--agents-status');
st = r.body.data || {};
ok(st.disabled === true, '清理后 status 报 disabled', st);
checkHistory(false, '彻底清理后两个宿主的历史都不再显示');
ok(
  (st.installed || []).every((item) => !(item.events || []).length),
  '清理后 status 报没有我们的 hook',
  st,
);
r = report('--agents-install');
ok(r.code === 0 && r.body.ok === true, '清理后能重新安装', r.body);
r = report('--agents-status');
st = r.body.data || {};
ok(st.disabled === false, '重新安装后 disabled 复位', st);
checkHistory(true, '重新启用后两份宿主历史仍在且恢复显示');
ok(fs.existsSync(claude), '重新安装后 claude 配置又有了');

// 15. 空 stdin / 非 JSON：脚本不许挂、不许报错
for (const body of [Buffer.alloc(0), Buffer.from('not json at all')]) {
  r = run(['--agents-event', 'codex', 'SessionStart'], body);
  ok(r.status === 0, `脚本吃 ${body.length} 字节垃圾也 exit 0`, r.stderr);
}

// 16. DSH 缓存：缺目录是空来源；坏文件只跳过自己；状态和时间从缓存算
ok(!fs.existsSync(dshDir), 'DSH 临时目录一开始不存在');
r = report('--agents-sessions');
ok(
  r.code === 0 && Array.isArray(r.body.data) && r.body.data.every((item) => !String(item.id).startsWith('dsh:')),
  'DSH 目录不存在时没有 DSH 会话',
  r.body.data,
);

const dshCache = path.join(dshDir, 'storages', 'session_projcache', 'sessions');
fs.mkdirSync(dshCache, { recursive: true });
const now = Date.now();
const writeDsh = (stem, body, mtime = new Date()) => {
  const file = path.join(dshCache, `${stem}.json`);
  fs.writeFileSync(file, JSON.stringify(body), 'utf8');
  fs.utimesSync(file, mtime, mtime);
  return file;
};
const dshOpenFile = writeDsh('11111111-1111-1111-1111-111111111111', {
  record: {
    identity: { cwd: path.join(tmp, 'repo') },
    rows: {
      title: { val: 'DSH 任务' },
      turnBoundary: { val: { openTurnStartSeq: 5, lastTurn: 1 } },
      sessionListMetadata: { val: { lastPromptAt: now - 1000 } },
    },
  },
});
const dshOpenBody = fs.readFileSync(dshOpenFile, 'utf8');
writeDsh('22222222-2222-2222-2222-222222222222', {
  record: {
    identity: { cwd: path.join(tmp, 'repo') },
    rows: {
      title: { val: '等你回答' },
      userQuestions: { val: { questions: { active: [{ id: 1 }, { id: 2 }] } } },
      turnBoundary: { val: { openTurnStartSeq: 7, lastTurn: 1 } },
    },
  },
});
writeDsh('33333333-3333-3333-3333-333333333333', {
  record: {
    identity: { cwd: path.join(tmp, 'repo') },
    rows: {
      title: { val: '刚完成' },
      turnBoundary: { val: { openTurnStartSeq: null, lastTurn: 3 } },
    },
  },
});
writeDsh('44444444-4444-4444-4444-444444444444', {
  record: {
    identity: { cwd: path.join(tmp, 'repo') },
    rows: { title: { val: '状态未知' } },
  },
});
writeDsh(
  '55555555-5555-5555-5555-555555555555',
  {
    record: {
      identity: { cwd: path.join(tmp, 'repo') },
      rows: {
        title: { val: '停太久了' },
        turnBoundary: { val: { openTurnStartSeq: 9, lastTurn: 1 } },
      },
    },
  },
  new Date(now - 31 * 60 * 1000),
);
fs.writeFileSync(path.join(dshCache, 'broken.json'), '{', 'utf8');

r = report('--agents-sessions');
ok(r.code === 0 && r.body.ok === true, '有 DSH 缓存时 --agents-sessions 仍 ok', r.body);
const dshSessions = (r.body.data || []).filter((item) => String(item.id).startsWith('dsh:'));
const dshById = Object.fromEntries(dshSessions.map((item) => [item.id, item]));
const dshId = (stem) => `dsh:${stem}`;
ok(dshSessions.length === 5, '读出 5 条 DSH 会话，坏文件跳过', dshSessions.map((item) => item.id));
ok(!('dsh:broken' in dshById), '坏会话文件没有出现在列表里');
ok(
  dshById[dshId('11111111-1111-1111-1111-111111111111')]?.state === 'working',
  'DSH 回合开着是 working',
  dshById[dshId('11111111-1111-1111-1111-111111111111')],
);
ok(
  dshById[dshId('11111111-1111-1111-1111-111111111111')]?.source === 'dsh'
    && dshById[dshId('11111111-1111-1111-1111-111111111111')]?.agent === 'DSH',
  'DSH 会话来源和显示名正确',
);
ok(
  dshById[dshId('11111111-1111-1111-1111-111111111111')]?.title === 'DSH 任务',
  'DSH 标题来自缓存',
);
ok(
  dshById[dshId('22222222-2222-2222-2222-222222222222')]?.state === 'waiting'
    && String(dshById[dshId('22222222-2222-2222-2222-222222222222')]?.detail || '').includes('问题'),
  'DSH 有待回答的问题时是 waiting',
);
ok(
  dshById[dshId('33333333-3333-3333-3333-333333333333')]?.state === 'done',
  'DSH 回合刚结束是 done',
);
ok(
  dshById[dshId('44444444-4444-4444-4444-444444444444')]?.state === 'unknown',
  'DSH 没有回合信息时是 unknown，不猜 done',
);
ok(
  dshById[dshId('55555555-5555-5555-5555-555555555555')]?.state === 'unknown'
    && String(dshById[dshId('55555555-5555-5555-5555-555555555555')]?.detail || '').includes('分钟'),
  'DSH 回合开着但停太久，降成 unknown',
);
ok(fs.readFileSync(dshOpenFile, 'utf8') === dshOpenBody, '读 DSH 缓存不修改原文件');

console.log(`\n${checks - failed}/${checks} 通过`);
process.exit(failed ? 1 : 0);
