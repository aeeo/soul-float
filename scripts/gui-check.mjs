#!/usr/bin/env node
/**
 * 界面渲染与事件订阅验证（浏览器里跑，不开真实 App）。
 *
 * 真实 App 的窗口坐标用系统窗口列表核对，但截图在本机不可用，
 * 所以这里用桩替换 window.__TAURI__，把五个窗口角色（条 / 更多 / 提示条 / 悬停提示 / 设置）真实渲染一遍：
 * 元素在不在、样式对不对、事件订阅成不成、点击、编辑、拖宽有没有落到正确的命令上。
 *
 * 运行：node scripts/gui-check.mjs
 * 依赖：仓库根 node_modules 里的 playwright-core，以及本机已装的 Chrome。
 */
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PROJECT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const require = createRequire(path.join(PROJECT, 'package.json'));
const { chromium } = require('playwright-core');

const URL = `file://${path.join(PROJECT, 'web', 'index.html')}`;

const A = (id, label, category) => ({ id, label, category, arg: null, keys: null, unsupported: false });
const ACTIONS = [
  A('maximize', '最大', '窗口'), A('minimize', '最小', '窗口'), A('esc', 'Esc', '键盘'), A('copy', '复制', '编辑'),
  A('volUp', '音量+', '声音亮度'), A('tab', 'Tab', '键盘'), A('home', 'Home', '键盘'),
  A('runApp', '启动应用', '自定义'), A('hotkey', '快捷键', '自定义'), A('runScript', '运行脚本', '自定义'),
  A('openUrl', '打开网址', '自定义'), A('typeText', '输入文本', '自定义'),
];
const CATEGORIES = ['窗口', '声音亮度', '编辑', '键盘', '自定义'];
const CONFIG = {
  version: 2, theme: 'auto', mode: 'pc', motion: true, size: 'md', cols: 1,
  buttons: [{ id: 'maximize' }, { id: 'minimize' }, { id: 'esc' }, { id: 'copy' }, { id: 'volUp' },
    { id: 'hotkey', arg: 'Ctrl+Shift+T', label: '重开标签' }],
  extras: [{ id: 'runApp', arg: 'Safari' }],
};
const view = (id, label, extra = {}) => ({ id, label, category: '', arg: null, keys: null, unsupported: false, ...extra });
const PINNED = [
  view('maximize', '最大'), view('minimize', '最小'), view('esc', 'Esc'), view('copy', '复制'), view('volUp', '音量+'),
  view('hotkey', '重开标签', { arg: 'Ctrl+Shift+T', keys: 'Ctrl+Shift+T' }),
];
const MORE = [view('tab', 'Tab'), view('home', 'Home'), view('runApp', '启动应用', { arg: 'Safari' })];
const STATE = {
  platform: 'macos', config_path: '/tmp/x/config.json', config: CONFIG,
  work: { x: 0, y: 38, w: 1710, h: 1074 }, strip: { x: 1662, y: 38, w: 48, h: 1074 },
  collapsed: false, settings_edit: null,
  free: { x: 0, y: 38, w: 1662, h: 1074 }, more_rect: { x: 1354, y: 664, w: 300, h: 440 }, more_open: false, more_mode: 'more',
  agents_rect: { x: 1354, y: 38, w: 300, h: 440 }, agents_source: 'codex', agents_todo: false, agents_open: false,
  source: 'file', issues: [], permission: { granted: false, hint: '需要辅助功能权限' },
  unsupported: ['win'], pinned: PINNED, more: MORE, actions: ACTIONS, categories: CATEGORIES,
  custom_actions: ['runApp', 'openUrl', 'runScript', 'typeText', 'hotkey'], unit: 48, show_names: false,
  tip_min_w: 56, tip_max_w: 260,
  config_gen: 0,
  agent_apps: [
    { id: 'codex', name: 'Codex', session: true, localSessions: false },
    { id: 'claude', name: 'Claude Code', session: true, localSessions: false },
    { id: 'dsh', name: 'DSH', session: true, localSessions: true },
    { id: 'workbuddy', name: 'WorkBuddy', session: true, localSessions: true },
    { id: 'qoder', name: 'Qoder', session: true, localSessions: true },
    { id: 'doubao', name: '豆包', session: false, localSessions: false },
  ],
};
const withCfg = (patch, extra = {}) => ({ ...STATE, ...extra, config: { ...CONFIG, ...patch } });

// 编辑模式的按钮会抖动（设计如此），Playwright 认为抖动中的元素不稳定而不点击；编辑相关的检查用关动效的状态
const STATE_NM = withCfg({ motion: false });

const TOAST = { message: '没有「辅助功能」权限', ok: false };

const HOOKS = {
  agentsPath: '/tmp/x/agents.json', eventsDir: '/tmp/x/agents', pendingEvents: 0,
  file: { schemaVersion: 1, updatedAt: 0, sessions: [] },
  installed: [
    { source: 'claude', configPath: '/tmp/x/.claude/settings.json', exists: true, events: ['Stop', 'SessionStart'] },
    { source: 'codex', configPath: '/tmp/x/.codex/hooks.json', exists: false, events: [] },
  ],
  disabled: false, off: false, stateDir: '/tmp/x',
};

let checks = 0;
let failed = 0;
function ok(cond, msg, detail) {
  checks += 1;
  if (cond) {
    console.log(`ok ${checks} - ${msg}`);
    return;
  }
  failed += 1;
  console.error(`not ok ${checks} - ${msg}`);
  if (detail !== undefined) console.error(`  ${JSON.stringify(detail)}`);
}

const browser = await chromium.launch({ channel: 'chrome' });

async function open(role, fixtures) {
  const page = await browser.newPage({ viewport: { width: 900, height: 700 } });
  // 机器同时跑别的构建时可能很挤：放宽动作等待时间，避免把 30 秒超时误报成界面坏了
  page.setDefaultTimeout(60_000);
  const errs = [];
  page.on('pageerror', (e) => errs.push(String(e)));
  page.on('console', (m) => {
    if (m.type() === 'error') errs.push(`console: ${m.text()}`);
  });
  await page.addInitScript(
    ({ role, fixtures }) => {
      window.__listeners = {};
      window.__calls = [];
      let gen = fixtures.get_state?.config_gen ?? 0;
      window.__TAURI__ = {
        core: {
          invoke: async (cmd, args) => {
            window.__calls.push({ cmd, args: JSON.parse(JSON.stringify(args ?? null)) });
            if (cmd === 'run_action' && (fixtures.fail_run || []).includes(args.id)) throw '没有「辅助功能」权限';
            if (cmd === 'install_agents' && fixtures.fail_install) throw '部分来源没装上（其余已装）：codex：没有权限';
            if (cmd === 'save_config' && fixtures.fail_save) throw '配置在外部被修改过，已重新载入，请确认后重试';
            if (role === 'settings' && cmd === 'save_config') {
              return { ...fixtures.get_state, config: args.cfg, config_gen: ++gen };
            }
            // 模拟「每次拉状态都换了一版配置」：用来测保存冲突
            if (cmd === 'get_state' && fixtures.gen_bump) {
              gen += 1;
              return { ...fixtures.get_state, config_gen: gen };
            }
            if (cmd === 'preview_strip' && fixtures.slow && !window.slowOnce) {
              window.slowOnce = true;
              await new Promise(resolve => setTimeout(resolve, 850));
            }
            if (cmd === 'agent_apps_status' && !('agent_apps_status' in fixtures)) {
              return [
                { id: 'codex', name: 'Codex', session: true, localSessions: false, installed: false, running: true },
                { id: 'claude', name: 'Claude Code', session: true, localSessions: false, installed: false, running: true },
                { id: 'dsh', name: 'DSH', session: true, localSessions: true, installed: false, running: true },
              ];
            }
            return cmd in fixtures ? fixtures[cmd] : null;
          },
        },
        event: {
          listen: async (name, cb) => {
            window.__listeners[name] = cb;
            return () => {};
          },
        },
        window: { getCurrentWindow: () => ({ label: role }) },
      };
    },
    { role, fixtures },
  );
  await page.goto(URL);
  await page.waitForTimeout(400);
  return { page, errs };
}
const calls = (page, cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);

/* ---------------- 条 ---------------- */
{
  const { page, errs } = await open('strip', {
    get_state: STATE, fail_run: ['volUp'], preview_strip: [2, 96], slow: true, set_cols: withCfg({ cols: 2 }), save_config: STATE_NM,
  });
  const info = await page.evaluate(() => {
    const tile = document.querySelector('.cell[data-i="0"] .tile');
    const esc = document.querySelector('.cell[data-i="2"] .cap');
    const grid = document.querySelector('.grid');
    return {
      strip: !!document.querySelector('.strip'),
      bogus: document.querySelectorAll('[classname]').length,
      cells: document.querySelectorAll('.grid .cell[data-i]').length,
      tileW: tile ? tile.getBoundingClientRect().width : 0,
      cols: getComputedStyle(grid).gridTemplateColumns.split(' ').length,
      escText: esc ? esc.textContent : null,
      escL: esc ? esc.dataset.l : null,
      grabDisplay: getComputedStyle(document.querySelector('.grab')).display,
      logo: !!document.querySelector('.foot .logo img'),
      names: document.body.dataset.names,
      motion: document.body.dataset.motion,
      listeners: Object.keys(window.__listeners),
      ready: window.__calls.filter((c) => c.cmd === 'frontend_ready'),
    };
  });
  ok(info.strip && info.bogus === 0, '条：.strip 存在，没有 classname 这种无用属性', info);
  ok(info.cells === 6, '条：6 个按钮都画出来了', info.cells);
  ok(info.tileW === 40, '条：电脑模式按钮 40px（48 − 8，两侧各留 4px）', info.tileW);
  ok(info.cols === 1, '条：1 列', info.cols);
  ok(info.escText === 'Esc' && info.escL === '3', '条：键盘类用键帽显示，字号档位按字数', info);
  ok(await page.locator('.logo img').evaluate(img => img.naturalWidth >= 256), '高清底部图标');
  ok(info.logo, '条：底部显示程序图标', info);
  ok(info.grabDisplay === 'none', '条：内容不溢出时不显示拖宽条', info);
  ok(info.names === '0', '条：电脑模式不常驻名称', info.names);
  ok(info.listeners.includes('state'), '条：订阅了 state 事件', info.listeners);
  ok(info.ready.length === 1 && info.ready[0].args.events === true, '条：回报就绪且事件通道正常', info.ready);

  await page.click('.cell[data-i="0"] .tile');
  const run1 = await calls(page, 'run_action');
  ok(run1.length === 1 && run1[0].args.id === 'maximize' && run1[0].args.arg === null, '条：点按钮 → run_action(maximize)', run1);

  await page.click('.cell[data-i="4"] .tile');
  await page.waitForTimeout(100);
  const toasts = await calls(page, 'show_toast');
  ok(toasts.length === 1 && toasts[0].args.ok === false, '条：动作失败 → 弹提示条（失败必须看得见）', toasts);

  const logo = page.locator('.foot [data-act="settings"]');
  await logo.click();
  ok((await calls(page, 'open_settings')).length === 1 && await page.locator('.foot button').count() === 1 &&
    !(await calls(page, 'toggle_more')).length, '底部单 Logo 直接打开设置');
  await logo.click({ button: 'right' });
  ok(!(await calls(page, 'dock_menu')).length && await page.locator('.foot .x').isVisible(), '右键 Logo 进入栏内编辑');
  await logo.click({ button: 'right' });
  await page.click('.dock-divider', { button: 'right' });
  ok((await calls(page, 'dock_menu')).length === 1, '右键分隔线调用原生菜单');
  await page.evaluate((payload) => window.__listeners.state({ payload }), STATE_NM);
  const beforeEdit = await page.evaluate(() => document.querySelector('.strip').classList.contains('edit'));
  const toggleEdit = () => page.click('.cell[data-i="0"] .tile', { button: 'right' });
  await toggleEdit();
  ok((await calls(page, 'dock_menu')).length === 1, '右键动作不弹菜单');
  const byBtn = await page.evaluate(() => ({
    edit: document.querySelector('.strip').classList.contains('edit'),
    xShown: getComputedStyle(document.querySelector('.cell[data-i="0"] .x')).display,
  }));
  ok(!beforeEdit && byBtn.edit && byBtn.xShown === 'block', '条：右键动作进入编辑，✕ 出现', byBtn);

  // 点条上的空白处（不是按钮、不是拖宽条）→ 退出编辑
  await page.click('.grid', { position: { x: 20, y: 3 } });
  const afterBlank = await page.evaluate(() => document.querySelector('.strip').classList.contains('edit'));
  ok(afterBlank === false, '条：点空白处自动退出编辑（改动点一下就落盘，退出即已保存）', afterBlank);

  // 条与「更多」都是自己的窗口：点条上的空白也要能收起「更多」
  await page.evaluate((payload) => window.__listeners.state({ payload }), { ...STATE_NM, more_open: true });
  await page.click('.grid', { position: { x: 20, y: 3 } });
  ok((await calls(page, 'close_more')).length === 1, '条：点空白处顺手收起「更多」', await calls(page, 'close_more'));
  // 添加小框里正在输入：点条上空白不收起（和面板内的保护一致）
  await page.evaluate((payload) => window.__listeners.state({ payload }),
    { ...STATE_NM, more_open: true, more_mode: 'add' });
  await page.click('.grid', { position: { x: 20, y: 3 } });
  ok((await calls(page, 'close_more')).length === 1, '条：添加小框时点空白不收起（正在输入）');

  // 条外的点击由 Rust 的全局监听推过来
  await toggleEdit();
  await page.evaluate(() => window.__listeners.outside({ payload: null }));
  const afterOutside = await page.evaluate(() => document.querySelector('.strip').classList.contains('edit'));
  ok(afterOutside === false, '条：收到「点条外空白」事件 → 退出编辑', afterOutside);
  ok(await page.evaluate(() => Object.keys(window.__listeners).includes('outside')), '条：订阅了 outside 事件');

  await toggleEdit();
  await page.click('.foot [data-act="add"]');
  const addCalls = await calls(page, 'open_settings');
  ok(addCalls.at(-1)?.args.edit === true, '编辑态点加号直达设置按钮面板');
  await toggleEdit();

  // Rust 推新状态：3 列 + 深色 + 动效关 + 触摸模式
  const after = await page.evaluate((payload) => {
    window.__listeners.state({ payload });
    const grid = document.querySelector('.grid');
    return {
      cols: getComputedStyle(grid).gridTemplateColumns.split(' ').length,
      theme: document.documentElement.dataset.theme,
      motion: document.body.dataset.motion,
      mode: document.body.dataset.mode,
      names: document.body.dataset.names,
      nm: getComputedStyle(document.querySelector('.nm')).display,
      tileW: document.querySelector('.tile').getBoundingClientRect().width,
      grabW: parseFloat(getComputedStyle(document.querySelector('.grab')).width),
      handleOpacity: parseFloat(getComputedStyle(document.querySelector('.grab'), '::after').opacity),
      handleH: parseFloat(getComputedStyle(document.querySelector('.grab'), '::after').height),
    };
  }, {
    ...withCfg({ cols: 3, theme: 'dark', motion: false, mode: 'touch' }),
    unit: 64,
    show_names: true,
    pinned: [...PINNED, ...PINNED, ...PINNED, ...PINNED, ...PINNED, ...PINNED],
  });
  ok(after.cols === 3, '条：收到事件后按 3 列重排', after);
  ok(after.theme === 'dark', '条：深色主题生效', after.theme);
  ok(after.motion === 'off', '条：动效开关关 → body[data-motion=off]', after.motion);
  ok(after.mode === 'touch' && after.names === '1' && after.nm === 'block', '条：触摸模式常驻名称', after);
  ok(after.tileW === 56, '条：触摸模式按钮 56px（64 − 8）', after.tileW);
  ok(after.grabW === 22 && after.handleOpacity > 0.4 && after.handleH === 88,
    '条：触摸模式拖宽条 22px、把手 88px 高且能看见', after);

  // 回到电脑模式，测编辑
  await page.evaluate((payload) => window.__listeners.state({ payload }), STATE_NM);
  await toggleEdit();
  const edit = await page.evaluate(() => ({
    edit: document.querySelector('.strip').classList.contains('edit'),
    xShown: getComputedStyle(document.querySelector('.cell[data-i="0"] .x')).display,
    extra: document.querySelectorAll('.foot .cell:not(:has(.logo))').length,
  }));
  ok(edit.edit && edit.xShown === 'block', '编辑：右键进入编辑，✕ 出现', edit);
  ok(edit.extra === 2, '编辑：末尾有「新建」与「完成」两格', edit);
  await page.click('.cell[data-i="1"] .x');
  const sv = await calls(page, 'save_config');
  ok(sv.length === 1 && sv[0].args.cfg.buttons.length === 5 && !sv[0].args.cfg.buttons.some((b) => b.id === 'minimize'),
    '编辑：点 ✕ → save_config，条上少了最小化', sv.length && sv[0].args.cfg.buttons.map((b) => b.id));
  await page.click('.cell[data-i="5"] .x').catch(() => {});

  // 自定义项被移出条：进「更多」，不丢
  await page.evaluate((payload) => window.__listeners.state({ payload }), STATE_NM);
  await page.click('.cell[data-i="5"] .x');
  const sv2 = await calls(page, 'save_config');
  const last = sv2[sv2.length - 1].args.cfg;
  ok(last.extras.some((b) => b.id === 'hotkey' && b.arg === 'Ctrl+Shift+T') && !last.buttons.some((b) => b.id === 'hotkey'),
    '编辑：自定义项移出条时进「更多」，不丢', last);

  // 拖左边缘改宽度：真实指针事件（需要指针捕获）
  await page.evaluate((payload) => window.__listeners.state({ payload }), STATE_NM);
  const previewsBefore = (await calls(page, 'preview_strip')).length;
  await page.mouse.move(3, 350);
  await page.mouse.down();
  await page.mouse.move(40, 350);
  await page.waitForTimeout(100);
  await page.mouse.up();
  ok((await calls(page, 'preview_strip')).length === previewsBefore,
    '拖宽：内容放得下时不显示把手，左缘拖动不启动');
  await page.evaluate((payload) => window.__listeners.state({ payload }), {
    ...STATE_NM,
    pinned: [...PINNED, ...PINNED, ...PINNED, ...PINNED],
  });
  const handle = await page.evaluate(() => {
    const strip = document.querySelector('.strip');
    const grab = document.querySelector('.grab');
    const r = grab.getBoundingClientRect();
    return {
      scrolls: strip.classList.contains('scrolls'),
      display: getComputedStyle(grab).display,
      w: r.width, h: r.height,
      top: r.top, bottom: r.bottom,
      barH: getComputedStyle(grab, '::after').height,
    };
  });
  ok(handle.scrolls && handle.display === 'block' && handle.w === 12 && handle.h === 56 &&
    handle.barH === '56px', '拖宽：内容溢出时只显示中间 56px 小条', handle);
  const previewsBeforeOverflow = (await calls(page, 'preview_strip')).length;
  for (const y of [handle.top - 20, handle.bottom + 20]) {
    await page.mouse.move(3, y);
    await page.mouse.down();
    await page.mouse.move(40, y);
    await page.waitForTimeout(80);
    await page.mouse.up();
  }
  ok((await calls(page, 'preview_strip')).length === previewsBeforeOverflow,
    '拖宽：小条上方和下方的条边不能拖动');
  await page.evaluate(() => document.querySelector('.strip').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
  await page.mouse.move(3, 350);
  await page.mouse.down();
  await page.mouse.move(40, 350);
  await page.waitForTimeout(200);
  await page.mouse.up();
  await page.waitForTimeout(1000);
  const snap = await calls(page, 'preview_strip');
  const setc = await calls(page, 'set_cols');
  ok(snap.length >= 1 && typeof snap[0].args.width === 'number', '拖宽：像素宽度交给 Rust 的 snap_cols 吸附', snap);
  ok(setc.at(-1)?.args.cols === 2, '拖宽：慢响应超过 500ms 仍保存最终列数', setc);
  ok(setc.length === 1 && setc[0].args.cols === 2,
    '拖宽：拖动中只改窗口，松手那次才落盘', setc);
  ok(errs.length === 0, '条：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 多列排列：列纵向、从右向左 ---------------- */
{
  // 一列能放几个是按实际高度量的（条铺满屏幕）：把视口压矮，6 个按钮就正好跨两列、每列 3 个
  const { page, errs } = await open('strip', { get_state: withCfg({ cols: 2 }) });
  await page.setViewportSize({ width: 120, height: 300 });
  await page.waitForTimeout(150);
  const geo = await page.evaluate(() => ({
    cells: [...document.querySelectorAll('.grid .cell[data-i]')].map((c) => {
      const r = c.getBoundingClientRect();
      return { i: Number(c.dataset.i), x: Math.round(r.left), y: Math.round(r.top) };
    }),
    foot: [...document.querySelectorAll('.foot .cell')].map((c) => Math.round(c.getBoundingClientRect().left)),
  }));
  const right = geo.cells.filter((c) => c.x === geo.cells[0].x);
  const left = geo.cells.filter((c) => c.x < geo.cells[0].x);
  const rows = right.length;
  const colStep = left.length ? geo.cells[0].x - left[0].x : 0;
  // 期望：第 k 个按钮落在「从右数第 floor(k/rows) 列、第 k%rows 行」，行高 = 48（标准档）
  const expect = geo.cells.map((c, k) => ({
    i: k, x: geo.cells[0].x - Math.floor(k / rows) * colStep,
    y: geo.cells[0].y + (k % rows) * 48,
  }));
  ok(geo.cells.length === 6 && rows > 1 && left.length > 0 && colStep > 0,
    '多列：6 个按钮排成两列（一列几个按实际高度算，不是写死的）', geo.cells);
  ok(geo.cells.every((c, k) => c.i === expect[k].i && c.x === expect[k].x && c.y === expect[k].y),
    '多列：先排满最右列从上到下，再向左一列继续从上到下（从右向左、列纵向）', geo.cells);
  ok(right.map((c) => c.i).join(',') === [...Array(rows)].map((_, k) => k).join(','),
    '多列：最右列拿到配置里的前几个（顺序不错乱）', right.map((c) => c.i));
  ok(left.every((c, k) => c.i === rows + k), '多列：左侧一列接着往后数，不跳号', left.map((c) => c.i));
  ok(geo.foot.length === 1 && geo.foot[0] === (120 - 48) / 2,
    '多列：底部唯一的程序图标在面板中间', geo.foot);
  ok(errs.length === 0, '多列：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 更多 ---------------- */
{
  const { page, errs } = await open('more', { get_state: STATE, save_config: STATE });
  const info = await page.evaluate(() => ({
    box: !!document.querySelector('.more'),
    items: document.querySelectorAll('.mi').length,
    names: [...document.querySelectorAll('.mi .t')].map((n) => n.textContent),
    hint: !!document.querySelector('.hint'),
    listeners: Object.keys(window.__listeners),
    ready: window.__calls.filter((c) => c.cmd === 'frontend_ready'),
  }));
  ok(info.box && info.items === 3, '更多：3 项都画出来了', info);
  ok(info.names[2] === 'Safari', '更多：没起名的自定义项显示参数里的名字', info.names);
  ok(info.listeners.includes('state') && info.ready.length === 1 && info.ready[0].args.events === true, '更多：订阅事件并回报就绪', info);
  await page.click('.mi:nth-child(1)');
  const r = await calls(page, 'run_action');
  ok(r.length === 1 && r[0].args.id === 'tab', '更多：点一项 → run_action(tab)', r);
  await page.evaluate(() => document.querySelector('.mi:nth-child(3)').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
  const sv = await calls(page, 'save_config');
  const cfg = sv.length ? sv[0].args.cfg : null;
  ok(cfg && cfg.buttons.some((b) => b.id === 'runApp' && b.arg === 'Safari') && cfg.extras.length === 0,
    '更多：右键 → 固定到条上（从 extras 挪进 buttons）', cfg);
  ok((await calls(page, 'close_more')).length === 0, '更多：点动作本身不收起面板（可以连点）');

  // 面板自己的窗口不算「点在外面」：点里面的空白 / 右上角设置也要收起
  await page.click('.more', { position: { x: 295, y: 10 } });
  ok((await calls(page, 'close_more')).length === 1, '更多：点面板里的空白 → close_more');
  await page.click('.hd button');
  ok((await calls(page, 'open_settings')).length === 1, '更多：点右上角「设置」→ open_settings');
  await page.keyboard.press('Escape');
  ok((await calls(page, 'close_more')).length === 2, '更多：Esc → close_more');
  ok(errs.length === 0, '更多：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 添加小框（更多窗口的 add 模式） ---------------- */
{
  const ADD = { ...STATE, more_open: true, more_mode: 'add' };
  const { page, errs } = await open('more', { get_state: ADD, save_config: ADD });
  const info = await page.evaluate(() => ({
    add: document.querySelector('.more').classList.contains('add'),
    hd: document.querySelector('.more .hd span').textContent,
    pins: document.querySelectorAll('.mi .pin').length,
    items: document.querySelectorAll('.mi').length,
    recorder: !!document.querySelector('.newbox .rec'),
  }));
  ok(info.add && info.hd === '添加到条上', '添加小框：标题与模式都对', info);
  ok(info.items === 3 && info.pins === 3, '添加小框：内置动作每项都带「+」角标', info);
  ok(info.recorder, '添加小框：下半有新建自定义项（默认组合键录入框）', info);

  await page.click('.mi:nth-child(1)');
  const sv = await calls(page, 'save_config');
  ok(sv.length === 1 && sv[0].args.cfg.buttons.some((b) => b.id === 'tab') && (await calls(page, 'run_action')).length === 0,
    '添加小框：点一项直接加到条上，不执行动作', sv.length && sv[0].args.cfg.buttons.map((b) => b.id));

  await page.click('.newbox .rec');
  await page.keyboard.press('Control+Shift+KeyK');
  await page.fill('.newbox input[placeholder="名称（可空）"]', '小框快捷键');
  await page.click('button:text-is("新建并加到条上")');
  const sv2 = await calls(page, 'save_config');
  const last = sv2.length ? sv2[sv2.length - 1].args.cfg : null;
  ok(last && last.buttons.some((b) => b.id === 'hotkey' && b.arg === 'Ctrl+Shift+K' && b.label === '小框快捷键'),
    '添加小框：新建的自定义快捷键直接进条上', last && last.buttons);

  // 添加小框里正在输入，点空白不收起（否则误点一下输入全丢）
  await page.click('.more', { position: { x: 295, y: 600 } });
  ok((await calls(page, 'close_more')).length === 0, '添加小框：点空白不收起（正在输入）');

  await page.evaluate(() => window.__listeners.outside({ payload: null }));
  ok((await calls(page, 'close_more')).length === 1, '添加小框：点条外空白 → close_more');
  ok(errs.length === 0, '添加小框：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 提示条 ---------------- */
{
  const { page, errs } = await open('toast', { get_toast: TOAST });
  const info = await page.evaluate(() => {
    const t = document.querySelector('.toast');
    return { text: t && t.textContent, cls: t && t.className, listeners: Object.keys(window.__listeners) };
  });
  ok(info.text === TOAST.message && info.cls.includes('bad'), '提示条：先拉到最近一条（第一条不丢）', info);
  ok(info.listeners.includes('toast'), '提示条：订阅了 toast 事件', info.listeners);
  const after = await page.evaluate(() => {
    window.__listeners.toast({ payload: { message: '已完成', ok: true } });
    const t = document.querySelector('.toast');
    return { text: t.textContent, cls: t.className };
  });
  ok(after.text === '已完成' && after.cls.includes('ok'), '提示条：收到事件后更新', after);
  ok(errs.length === 0, '提示条：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 设置 ---------------- */
{
  const slider = await open('settings', { get_state: STATE, save_config: STATE });
  await slider.page.setViewportSize({ width: 320, height: 620 });
  await slider.page.click('button:text-is("4 列")');
  await slider.page.locator('.appearance .field').filter({ hasText: '显示名称' }).getByText('开启').click();
  const changes = await calls(slider.page, 'save_config');
  ok(changes.length === 2 && changes[0].args.cfg.cols === 4 && changes[1].args.cfg.show_names &&
    changes[1].args.cfg.cols === 4, '设置：列数和名称即时保存，保留上一次改动');
  ok(await slider.page.evaluate(() => document.body.scrollWidth <= innerWidth), '设置：320 宽无横向溢出');
  await slider.page.click('.auto-switch');
  ok((await calls(slider.page, 'save_config')).at(-1).args.cfg.auto_hide === true, '自动隐藏即时保存');
  await slider.page.evaluate(() => window.__listeners['settings-target']({ payload: true }));
  await slider.page.click('.filters button:text-is("窗口")');
  ok(await slider.page.locator('.manage ul:first-of-type li').count() === 2, '分类只显示对应的已固定动作');
  await slider.page.click('.filters button:text-is("全部")');
  await slider.page.locator('.manage .available button').first().click();
  ok(await slider.page.locator('.manage ul:first-of-type li').count() === 7 &&
    (await calls(slider.page,'save_config')).at(-1).args.cfg.buttons.length === 7, '面板添加即时保存');
  await slider.page.fill('.manage input','不存在的名称');
  ok(await slider.page.locator('.catalog li:visible').count() === 0, '搜索过滤已添加和可添加项');
  await slider.page.fill('.manage input','');
  await slider.page.fill('input[placeholder="名称（可空）"]', '未保存的草稿');
  await slider.page.evaluate(() => {
    window.dispatchEvent(new Event('blur'));
    window.dispatchEvent(new Event('focus'));
  });
  await slider.page.waitForTimeout(150);
  ok(!(await calls(slider.page, 'close_settings')).length, '短暂的焦点转移不会隐藏面板');
  await slider.page.click('.close-settings');
  ok((await calls(slider.page, 'close_settings')).length === 1, '关闭按钮收起设置');
  await slider.page.evaluate(() => window.__listeners['settings-target']({ payload: false }));
  await slider.page.click('[data-tab="buttons"]');
  ok(await slider.page.inputValue('input[placeholder="名称（可空）"]') === '未保存的草稿' &&
    await slider.page.locator('.manage ul:first-of-type li').count() === 7, '重开设置保留名称草稿和已固定项');
  await slider.page.evaluate(() => {
    Object.defineProperty(document, 'hasFocus', { configurable: true, value: () => false });
    window.dispatchEvent(new Event('blur'));
  });
  await slider.page.waitForTimeout(160);
  ok((await calls(slider.page, 'close_settings')).length === 2, '持续失焦时收起面板');
  await slider.page.close();
  const APPS = [
    { id: 'codex', name: 'Codex', session: true, localSessions: false, installed: true, running: false },
    { id: 'workbuddy', name: 'WorkBuddy', session: true, localSessions: true, installed: true, running: true },
    { id: 'doubao', name: '豆包', session: false, localSessions: false, installed: false, running: false },
  ];
  const { page, errs } = await open('settings', { get_state: STATE, save_config: STATE, agents_hooks_status: HOOKS, agent_apps_status: APPS });
  const info = await page.evaluate(() => ({
    h1: document.querySelector('h1') && document.querySelector('h1').textContent,
    cards: document.querySelectorAll('.card').length,
    warn: document.querySelectorAll('.msg.warn').length,
    saveDisabled: [...document.querySelectorAll('button')].find((b) => b.textContent === '保存').disabled,
    ready: window.__calls.filter((c) => c.cmd === 'frontend_ready'),
    scroller: document.querySelector('.settings-body') ? getComputedStyle(document.querySelector('.settings-body')).overflowY : '',
    foot: !!document.querySelector('.settings-foot'),
  }));
  ok(info.h1 === '灵魂侧边栏' && info.cards === 3, '设置：通用页按外观 / 布局 / 状态分成三张卡', info);
  ok(info.warn === 1, '设置：没有辅助功能权限时给出提示', info.warn);
  ok(info.scroller === 'auto' && info.foot, '设置：单一滚动区 + 固定底栏', info);
  await page.waitForTimeout(60);
  const tabPill = await page.evaluate(() => {
    const p = document.querySelector('.settings-tab-pill');
    const b = document.querySelector('.settings-tabs button[aria-pressed="true"]');
    if (!p || !b) return null;
    const m = /translate\(([-\d.]+)px,\s*([-\d.]+)px\)/.exec(p.style.transform);
    return { x: m ? Number(m[1]) : null, y: m ? Number(m[2]) : null,
      w: parseFloat(p.style.width), bx: b.offsetLeft, by: b.offsetTop, bw: b.offsetWidth, tab: b.dataset.tab };
  });
  ok(tabPill && tabPill.tab === 'general' && Math.abs(tabPill.x - tabPill.bx) <= 0.5
    && Math.abs(tabPill.y - tabPill.by) <= 0.5 && Math.abs(tabPill.w - tabPill.bw) <= 0.5,
  '设置：分类标签滑块对准当前标签', tabPill);
  const enterAnim = await page.evaluate(() => {
    window.__listeners['settings-target']({ payload: false });
    const wrap = document.querySelector('.settings');
    return { enter: wrap.classList.contains('enter'), anim: getComputedStyle(wrap).animationName };
  });
  ok(enterAnim.enter && enterAnim.anim.includes('settings-in'),
    '设置：每次打开 / 重开时播放整窗进入动画', enterAnim);
  await page.click('[data-tab="buttons"]');
  await page.waitForTimeout(60);
  const tabPill2 = await page.evaluate(() => {
    const p = document.querySelector('.settings-tab-pill');
    const b = document.querySelector('.settings-tabs button[aria-pressed="true"]');
    if (!p || !b) return null;
    const m = /translate\(([-\d.]+)px,\s*([-\d.]+)px\)/.exec(p.style.transform);
    return { x: m ? Number(m[1]) : null, y: m ? Number(m[2]) : null,
      w: parseFloat(p.style.width), bx: b.offsetLeft, by: b.offsetTop, bw: b.offsetWidth, tab: b.dataset.tab };
  });
  ok(tabPill2 && tabPill2.tab === 'buttons' && Math.abs(tabPill2.x - tabPill2.bx) <= 0.5
    && Math.abs(tabPill2.y - tabPill2.by) <= 0.5 && Math.abs(tabPill2.w - tabPill2.bw) <= 0.5,
  '设置：切换分类后滑块跟着选中标签', tabPill2);
  const btnInfo = await page.evaluate(() => ({
    items: document.querySelectorAll('.card ul.items')[0].querySelectorAll('li').length,
    nestedScroll: (() => {
      const c = document.querySelector('.catalog');
      const s = document.querySelector('.settings-body');
      return c && s ? getComputedStyle(c).overflowY : '';
    })(),
  }));
  ok(btnInfo.items === 6, '设置：条上 6 个按钮列出来了', btnInfo.items);
  ok(btnInfo.nestedScroll === 'visible', '设置：按钮库不再有自己的滚动条（只保留外层一个）', btnInfo.nestedScroll);
  await page.click('[data-tab="agents"]');
  await page.waitForTimeout(150);
  const agentInfo = await page.evaluate(() => {
    const hooksCard = [...document.querySelectorAll('.card')].find((c) => c.querySelector('h2')?.textContent === 'Agents 接入');
    const apps = [...document.querySelectorAll('.agent-app-row')].map((r) => r.textContent);
    return { hooks: hooksCard ? hooksCard.textContent : null, apps };
  });
  ok(agentInfo.hooks
    && agentInfo.hooks.includes('Claude Code') && agentInfo.hooks.includes('已接入（2 个事件）')
    && agentInfo.hooks.includes('Codex') && agentInfo.hooks.includes('未接入（需要时会新建配置）')
    && agentInfo.hooks.includes('/tmp/x/.claude/settings.json') && agentInfo.hooks.includes('/tmp/x/.codex/hooks.json')
    && agentInfo.hooks.includes('DSH、WorkBuddy') && agentInfo.hooks.includes('不需要安装 hook'),
    '设置：Agents 接入卡列出两个来源的状态与配置路径（缺配置时不谎称「不创建」）', agentInfo.hooks);
  ok(agentInfo.apps.length === 3 && agentInfo.apps.some((t) => t.includes('WorkBuddy') && t.includes('已打开'))
    && agentInfo.apps.some((t) => t.includes('WorkBuddy') && t.includes('会话读取'))
    && agentInfo.apps.some((t) => t.includes('豆包') && t.includes('未安装')),
    '设置：Agent 管理列出常见 Agent 与本机状态', agentInfo.apps);
  await page.click('button:text-is("安装 / 修复")');
  await page.waitForTimeout(100);
  ok((await calls(page, 'install_agents')).length === 1, '设置：点「安装 / 修复」→ install_agents');
  ok((await calls(page, 'agents_hooks_status')).length >= 2, '设置：动作后重新拉一次接入状态');
  await page.click('button:text-is("移除 hook")');
  await page.waitForTimeout(100);
  ok((await calls(page, 'remove_agents_hooks')).length === 1, '设置：点「移除 hook」→ remove_agents_hooks');
  await page.click('button:has-text("彻底清理")');
  await page.waitForTimeout(100);
  const armText = await page.evaluate(() => [...document.querySelectorAll('button')]
    .map((b) => b.textContent).find((t) => t.includes('确认清理')));
  ok((await calls(page, 'clean_agents')).length === 0 && armText === '再点一次确认清理',
    '设置：「彻底清理」第一次只进入确认态，不发命令', { armText });
  await page.click('button:has-text("再点一次确认清理")');
  await page.waitForTimeout(100);
  ok((await calls(page, 'clean_agents')).length === 1, '设置：再点一次才真正 clean_agents');
  await page.click('[data-tab="general"]');
  await page.click('button:text-is("打开辅助功能设置")');
  ok((await calls(page, 'open_permission_settings')).length === 1, '设置：没权限时有「打开辅助功能设置」，点了直接打开系统页面');
  ok(info.saveDisabled === true, '设置：没改动时「保存」是灰的', info.saveDisabled);
  ok(info.ready.length === 1 && info.ready[0].args.events === true, '设置：回报就绪且事件通道正常', info.ready);

  await page.click('.seg button:has-text("深色")');
  const dark = await page.evaluate(() => ({
    theme: document.documentElement.dataset.theme,
    saveDisabled: [...document.querySelectorAll('button')].find((b) => b.textContent === '保存').disabled,
  }));
  ok(dark.theme === 'dark' && dark.saveDisabled && (await calls(page, 'save_config'))[0]?.args.cfg.theme === 'dark', '设置：选深色立刻生效并保存', dark);
  const segPill = await page.evaluate(() => {
    const seg = [...document.querySelectorAll('.seg')]
      .find((s) => [...s.querySelectorAll('button')].some((b) => b.textContent === '深色'));
    const p = seg?.querySelector(':scope > .seg-pill');
    const b = seg?.querySelector(':scope > button.on');
    if (!p || !b) return null;
    const m = /translate\(([-\d.]+)px,\s*([-\d.]+)px\)/.exec(p.style.transform);
    return { label: b.textContent, x: m ? Number(m[1]) : null, y: m ? Number(m[2]) : null,
      w: parseFloat(p.style.width), h: parseFloat(p.style.height),
      bx: b.offsetLeft, by: b.offsetTop, bw: b.offsetWidth, bh: b.offsetHeight };
  });
  ok(segPill && segPill.label === '深色' && Math.abs(segPill.x - segPill.bx) <= 0.5
    && Math.abs(segPill.y - segPill.by) <= 0.5 && Math.abs(segPill.w - segPill.bw) <= 0.5
    && Math.abs(segPill.h - segPill.bh) <= 0.5,
  '设置：分段选择的滑块贴在选中项上', segPill);

  // 按键大小：设置页里有四个档位，选了立刻预览
  const sizes = await page.evaluate(() => [...document.querySelectorAll('.seg')]
    .map((s) => [...s.querySelectorAll('button')].map((b) => b.textContent))
    .find((list) => list.includes('标准')));
  ok(sizes && sizes.join('') === '小标准大特大', '设置：按键大小有四档（小 / 标准 / 大 / 特大）', sizes);
  await page.click('.seg button:text-is("大")');
  const bigPreview = await page.evaluate(() => document.body.dataset.size);
  ok(bigPreview === 'lg', '设置：选「大」立刻预览（body[data-size=lg]）', bigPreview);

  await page.click('[data-tab="buttons"]');
  // 录入快捷键：点录入框，再按组合键
  await page.click('.rec');
  await page.keyboard.press('Control+Shift+KeyK');
  const rec = await page.evaluate(() => [...document.querySelectorAll('.rec .cap')].map((c) => c.textContent));
  ok(rec.join('+') === 'Ctrl+Shift+K', '设置：录入框把按下的组合键录成 Ctrl+Shift+K', rec);
  await page.fill('input[placeholder="名称（可空）"]', '我的快捷键');
  await page.click('.custom .seg button:text-is("可添加列表")');
  const placeSeg = await page.evaluate(() => [...document.querySelectorAll('.custom .seg button')]
    .map((b) => ({ text: b.textContent, on: b.classList.contains('on'), pressed: b.getAttribute('aria-pressed') })));
  ok(placeSeg.find((b) => b.text === '可添加列表')?.on && placeSeg.find((b) => b.text === '可添加列表')?.pressed === 'true'
    && placeSeg.find((b) => b.text === '条上')?.on === false,
    '设置：「放在」切换后立刻有选中反馈', placeSeg);
  await page.click('.custom .seg button:text-is("条上")');
  await page.click('button:text-is("添加")');
  const added = await page.evaluate(() => [...document.querySelectorAll('ul.items')[0].querySelectorAll('li .n')].map((n) => n.textContent));
  ok(added.length === 7 && added[6] === '我的快捷键', '设置：新建的快捷键进了条上的列表', added);

  await page.click('[data-tab="general"]');
  await page.click('button:text-is("3 列")');
  const quick = (await calls(page, 'save_config')).at(-1).args.cfg;
  ok(quick.cols === 3 && quick.buttons.length === 6, '即时保存不夹带待提交的快捷键');
  await page.click('button:text-is("保存")');
  await page.waitForTimeout(100);
  const sv = await calls(page, 'save_config');
  const cfg = sv.at(-1)?.args.cfg;
  ok(cfg && cfg.theme === 'dark' && cfg.buttons.some((b) => b.id === 'hotkey' && b.arg === 'Ctrl+Shift+K' && b.label === '我的快捷键'),
    '设置：保存 → save_config 带上主题与新快捷键', cfg);
  ok(cfg && cfg.size === 'lg', '设置：保存带上按键大小档位', cfg && cfg.size);
  ok(sv.length === 4 && sv.every((call, i) => call.args.baseGen === i),
    '设置：保存带上克隆时那一版配置的 config_gen（外部改过就会被拒）', sv.length && sv[0].args.baseGen);
  ok(errs.length === 0, '设置：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 设置：接入动作失败也要刷新状态 ---------------- */
{
  const { page, errs } = await open('settings', { get_state: STATE, save_config: STATE, agents_hooks_status: HOOKS, fail_install: true });
  await page.click('[data-tab="agents"]');
  await page.click('button:text-is("安装 / 修复")');
  await page.waitForTimeout(150);
  const after = await page.evaluate(() => ({
    bad: [...document.querySelectorAll('.msg.bad')].map((n) => n.textContent).join('|'),
    calls: window.__calls.filter((c) => c.cmd === 'agents_hooks_status').length,
    installs: window.__calls.filter((c) => c.cmd === 'install_agents').length,
  }));
  ok(after.installs === 1 && after.calls >= 2, '设置：安装命令失败时仍重拉接入状态（卡片与「其余已装」提示对得上）', after);
  ok(after.bad.includes('操作失败') && after.bad.includes('部分来源'), '设置：失败提示原样给到用户', after);
  ok(errs.length === 0, '设置：失败路径没有脚本报错', errs);
  await page.close();
}

/* ---------------- 保存冲突：不丢用户编辑 ---------------- */
{
  // gen_bump：每次拉状态都换一版配置，模拟「保存时发现配置被外部改过」
  const { page, errs } = await open('settings', { get_state: STATE, save_config: STATE, fail_save: true, gen_bump: true });
  await page.click('.seg button:has-text("深色")');
  await page.click('.seg button:text-is("大")');
  ok((await calls(page, 'save_config')).length === 1, '设置：冲突后不自动覆盖外部配置');
  await page.waitForTimeout(100);
  const after = await page.evaluate(() => ({
    note: [...document.querySelectorAll('.msg.warn')].map((n) => n.textContent).join('|'),
    theme: document.documentElement.dataset.theme,
    saveDisabled: [...document.querySelectorAll('button')].find((b) => b.textContent === '保存').disabled,
  }));
  ok(after.note.includes('再点一次保存'), '保存冲突：提示说明再点一次才会覆盖，不静默丢改动', after);
  ok(after.theme === 'dark' && after.saveDisabled === false, '保存冲突：用户的修改还在（主题仍是深色、保存仍可点）', after);
  ok(errs.length === 0, '保存冲突：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 悬停提示与文字截断 ---------------- */
{
  const SCRIPT = '/home/me/bin/清理下载目录里超过三十天的东西.sh';
  const LONG = '复制到剪贴板再粘贴过去';
  const st = {
    ...STATE,
    unit: 64,
    config: {
      ...CONFIG, mode: 'touch',
      buttons: [{ id: 'runScript', arg: SCRIPT, label: '清理下载' }, { id: 'maximize' }, { id: 'hotkey', arg: 'Cmd+W' }, { id: 'copy' }],
    },
    pinned: [
      view('runScript', '清理下载', { arg: SCRIPT }),
      view('maximize', '最大'),
      view('hotkey', '关闭标签页', { arg: 'Cmd+W', keys: 'Cmd+W' }),
      // 名字远长于格子：用来验「截断只留一个点」
      view('copy', LONG),
    ],
    show_names: true,
  };
  const { page, errs } = await open('strip', { get_state: st });

  // 悬停不是 pointerenter：条是不抢焦点的面板，WebKit 不派发 hover，
  // 由 Rust 的全局鼠标监听推 cursor 事件过来，前端用 elementFromPoint 找按钮
  const at = (pg, sel) => pg.evaluate((s) => {
    const r = document.querySelector(s).getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2, inside: true };
  }, sel);
  const cursor = (pg, p) => pg.evaluate((payload) => window.__listeners.cursor({ payload }), p);

  await cursor(page, await at(page, '.cell[data-i="0"] .tile'));
  const t1 = await calls(page, 'show_tip');
  const head = [...SCRIPT].slice(0, 20).join('');
  ok(t1.length === 1 && t1[0].args.text === '清理下载\n' + head, '悬停提示：脚本显示名字 + 录入内容的前 20 个字符', t1);
  ok(t1.length === 1 && t1[0].args.height > 20 && t1[0].args.offsetY > 0, '悬停提示：带上量好的高度与纵向位置', t1);
  const hot = await page.evaluate(() => [...document.querySelectorAll('.tile.hot')].map((n) => n.closest('.cell')?.dataset.i));
  ok(hot.length === 1 && hot[0] === '0', '悬停高亮：光标下的按钮加 .hot，其余不加（CSS :hover 在非 key 面板里不生效）', hot);
  const ghost = await page.evaluate(() => {
    const g = document.querySelector('.strip .ghost');
    const t = document.querySelector('.cell[data-i="0"] .tile');
    if (!g || !t) return null;
    const a = g.getBoundingClientRect(), b = t.getBoundingClientRect();
    return { on: g.classList.contains('on'), dx: Math.round(a.left - b.left),
      dy: Math.round(a.top - b.top), dw: Math.round(a.width - b.width), dh: Math.round(a.height - b.height) };
  });
  ok(ghost && ghost.on && Math.abs(ghost.dx) <= 1 && Math.abs(ghost.dy) <= 1
    && Math.abs(ghost.dw) <= 1 && Math.abs(ghost.dh) <= 1,
  '悬停高亮：跟随块贴住光标下的按钮', ghost);

  await cursor(page, await at(page, '.cell[data-i="1"] .tile'));
  const t2 = await calls(page, 'show_tip');
  ok(t2.length === 2 && t2[1].args.text === '最大', '悬停提示：普通按钮直接显示按钮内容', t2);
  ok((await calls(page, 'hide_tip')).length === 1, '悬停提示：移到另一个按钮上时先收起上一个', null);
  const follow = await page.evaluate(() => {
    const g = document.querySelector('.strip .ghost');
    const t = document.querySelector('.cell[data-i="1"] .tile');
    if (!g || !t) return null;
    const box = document.querySelector('.strip').getBoundingClientRect();
    const b = t.getBoundingClientRect();
    const m = /translate\(([-\d.]+)px,\s*([-\d.]+)px\)/.exec(g.style.transform);
    return { on: g.classList.contains('on'), x: m ? Number(m[1]) : null, y: m ? Number(m[2]) : null,
      tx: Math.round(b.left - box.left), ty: Math.round(b.top - box.top),
      transition: getComputedStyle(g).transitionDuration };
  });
  ok(follow && follow.on && Math.abs(follow.x - follow.tx) <= 1 && Math.abs(follow.y - follow.ty) <= 1
    && follow.transition.includes('0.3s'),
    '悬停高亮：移到另一个按钮后跟随块滑到新位置', follow);

  // 光标离开条也要收起，否则提示会一直挂在屏幕上
  await cursor(page, { x: 0, y: 0, inside: false });
  ok((await calls(page, 'hide_tip')).length === 2, '悬停提示：光标离开条 → 收起', null);
  ok((await page.evaluate(() => document.querySelectorAll('.hot').length)) === 0,
    '悬停高亮：光标离开条 → 清掉 .hot', null);
  ok(await page.evaluate(() => !document.querySelector('.strip .ghost').classList.contains('on')),
    '悬停高亮：光标离开条 → 跟随块收起', null);

  // 同一个按钮上反复推位置不应该反复弹提示
  await cursor(page, await at(page, '.cell[data-i="1"] .tile'));
  await cursor(page, await at(page, '.cell[data-i="1"] .tile'));
  ok((await calls(page, 'show_tip')).length === 3, '悬停提示：停在同一个按钮上不重复弹', null);

  // 文字超出按钮宽度时必须截断，不能顶出按钮
  const trunc = await page.evaluate(() => {
    const out = { over: [], styles: {} };
    for (const tile of document.querySelectorAll('.grid .cell[data-i] .tile')) {
      const tw = tile.getBoundingClientRect().width;
      for (const n of tile.querySelectorAll('.cap, .nm')) {
        const w = n.getBoundingClientRect().width;
        if (w > tw + 0.5) out.over.push({ cls: n.className, w, tw });
        const cs = getComputedStyle(n);
        out.styles[n.className] = cs.textOverflow + '/' + cs.overflow;
      }
      out.styles.tile = getComputedStyle(tile).overflow;
    }
    return out;
  });
  ok(trunc.over.length === 0, '截断：键帽与名称都不超出按钮宽度', trunc.over);

  ok(Object.values(trunc.styles).every((s) => s === 'clip/hidden' || s === 'hidden'),
    '截断：键帽与名称都不用 CSS 省略号（三个点太占地方），改由 JS 收成一个点', trunc.styles);

  // 截断标记是「一个点」：三个点等于又吃掉一个字，短名字会变成「只显示半个」
  const dots = await page.evaluate(() => [...document.querySelectorAll('.grid .cell[data-i] .cap, .grid .cell[data-i] .nm')]
    .map((n) => ({ full: n.dataset.full, text: n.textContent }))
    .filter((x) => x.text !== x.full));
  ok(dots.length >= 1, '截断：名字太长的按钮确实被截断了（这组用例里有一个 11 字的名字）', dots);
  ok(dots.every((x) => x.text.endsWith('·') && !x.text.includes('…')),
    '截断：放不下时收成「一个字 + 一个点」，不是三个点的省略号', dots);
  ok(errs.length === 0, '悬停提示：没有脚本报错', errs);

  // 提示气泡的宽度由内容决定：短提示只占内容那么宽，长提示夹在上限里。
  // 以前一律 300 宽，「最大」两个字也被撑成一条长条。
  const shortTip = (await calls(page, 'show_tip')).find((c) => c.args.text === '最大');
  ok(shortTip && shortTip.args.width > 0 && shortTip.args.width < 120,
    '悬停提示：短提示的气泡只占内容宽度（不再是固定的 300 宽）', shortTip && shortTip.args);
  ok(shortTip && shortTip.args.width >= st.tip_min_w && shortTip.args.width <= st.tip_max_w,
    '悬停提示：气泡宽度夹在 Rust 给的上下限之间', shortTip && shortTip.args);
  // 长提示（脚本名 + 路径）会被夹到上限，高度随宽度增长
  const longTip = (await calls(page, 'show_tip')).find((c) => c.args.text === t1[0].args.text);
  ok(longTip && longTip.args.width <= st.tip_max_w && longTip.args.width > shortTip.args.width,
    '悬停提示：长提示更宽，但不超过上限', { longTip: longTip && longTip.args, shortTip: shortTip && shortTip.args });
  await page.close();
}

/* ---------------- 按键大小档位 ---------------- */
{
  // 档位只改单列宽（Rust 的 Size）+ 字号图标（CSS 的 --cap-fs / --icon），两处必须同档
  const lg = { ...STATE, unit: 56, config: { ...CONFIG, size: 'lg' } };
  const { page, errs } = await open('strip', { get_state: lg });
  const big = await page.evaluate(() => {
    const tile = document.querySelector('.cell[data-i="0"] .tile');
    const svg = tile.querySelector('svg');
    const cap = document.querySelector('.cell[data-i="2"] .cap');
    return {
      size: document.body.dataset.size,
      platform: document.body.dataset.platform,
      tileW: tile.getBoundingClientRect().width,
      iconW: svg ? svg.getBoundingClientRect().width : 0,
      capFs: cap ? getComputedStyle(cap).fontSize : '',
    };
  });
  ok(big.size === 'lg' && big.platform === 'macos', '档位：body 上带 size 与 platform（平台决定底色浓度）', big);
  ok(big.tileW === 48, '档位：大档按钮 48px（56 − 8）', big.tileW);
  ok(parseFloat(big.iconW) === 26, '档位：大档图标跟着放大到 26px', big.iconW);
  ok(parseFloat(big.capFs) === 12.5, '档位：大档键帽字号 12.5px', big.capFs);

  // 切到小档：格子、图标、字号都要一起缩，不能只缩格子
  const small = await page.evaluate((payload) => {
    window.__listeners.state({ payload });
    const tile = document.querySelector('.cell[data-i="0"] .tile');
    const cap = document.querySelector('.cell[data-i="2"] .cap');
    return {
      size: document.body.dataset.size,
      tileW: tile.getBoundingClientRect().width,
      iconW: tile.querySelector('svg')?.getBoundingClientRect().width || 0,
      capFs: getComputedStyle(cap).fontSize,
      // 小档更容易截断，截断标记仍必须是一个点
      caps: [...document.querySelectorAll('.grid .cell[data-i] .cap')].map((n) => n.textContent),
    };
  }, { ...STATE, unit: 40, config: { ...CONFIG, size: 'sm' } });
  ok(small.size === 'sm' && small.tileW === 32, '档位：小档按钮 32px（40 − 8）', small);
  ok(parseFloat(small.iconW) === 19 && parseFloat(small.capFs) === 10, '档位：小档图标 19px、字号 10px', small);
  ok(small.caps.every((t) => !t.includes('…')), '档位：小档下截断标记仍是一个点', small.caps);
  ok(errs.length === 0, '档位：没有脚本报错', errs);
  await page.close();
}

/* ---------------- 档位 × 模式：八种组合的字号与格子 ---------------- */
{
  // 单列宽是 Rust 的事（core::Size::unit），字号与图标是 CSS 的事（--cap-fs / --icon），
  // 两张表靠手工同步，所以八种组合逐个量：格子 = 单列宽 − 8，图标与字号跟着档位走。
  const TABLE = [
    ['pc', 'sm', 40, 19, 10], ['pc', 'md', 48, 22, 11], ['pc', 'lg', 56, 26, 12.5], ['pc', 'xl', 64, 30, 14],
    ['touch', 'sm', 56, 23, 12], ['touch', 'md', 64, 26, 13], ['touch', 'lg', 72, 29, 14.5], ['touch', 'xl', 80, 32, 16],
  ];
  for (const [mode, size, unit, icon, capFs] of TABLE) {
    const st = { ...STATE, unit, config: { ...CONFIG, mode, size }, show_names: mode === 'touch' };
    const { page } = await open('strip', { get_state: st });
    const got = await page.evaluate(() => {
      // 0 号是「最大」（图标），2 号是「Esc」（键帽）：两种字形各取一个，别混着量
      const tile = document.querySelector('.cell[data-i="0"] .tile');
      const svg = tile.querySelector('svg');
      const cap = document.querySelector('.cell[data-i="2"] .cap');
      return {
        tile: tile.getBoundingClientRect().width,
        icon: svg ? svg.getBoundingClientRect().width : 0,
        fs: parseFloat(getComputedStyle(cap).fontSize),
        // 键帽不许顶出格子
        over: [...document.querySelectorAll('.cell[data-i] .cap, .cell[data-i] .nm')]
          .filter((n) => n.getBoundingClientRect().width > n.closest('.tile').getBoundingClientRect().width + 0.5).length,
      };
    });
    ok(got.tile === unit - 8 && got.icon === icon && got.fs === capFs && got.over === 0,
      `档位 × 模式：${mode}/${size} → 格子 ${unit - 8}、图标 ${icon}、字号 ${capFs}、键帽不出格`, got);
    await page.close();
  }
}

/* ---------------- 主题 × 平台：底色与字色必须成对 ---------------- */
{
  // 上一轮的坑：Windows 的深色覆盖写在 body 上、带 :not([data-theme="light"])，而 data-theme 挂在
  // <html> 上——那个 :not 恒为真，于是「系统深色 + 用户强制浅色」套上深色底、配浅色主题的深色字。
  const cases = [
    ['light', 'light', '浅色'],
    ['dark', 'dark', '深色'],
    ['dark', 'light', '系统深色 + 强制浅色'],
    ['light', 'dark', '系统浅色 + 强制深色'],
  ];
  for (const [scheme, theme, label] of cases) {
    const st = { ...STATE, platform: 'windows', config: { ...CONFIG, theme } };
    const { page } = await open('strip', { get_state: st });
    await page.emulateMedia({ colorScheme: scheme });
    await page.evaluate((payload) => window.__listeners.state({ payload }), st);
    const got = await page.evaluate(() => {
      const cs = getComputedStyle(document.querySelector('.strip'));
      const m = cs.backgroundColor.match(/rgba?\(([^)]+)\)/);
      const [r, g, b, a = '1'] = m[1].split(',').map((x) => x.trim());
      return { rgb: [+r, +g, +b], alpha: +a, ink: getComputedStyle(document.body).getPropertyValue('--ink').trim() };
    });
    // 底色和字色必须同向：浅底配深字、深底配浅字，不能一半一半
    const lightBg = (got.rgb[0] + got.rgb[1] + got.rgb[2]) / 3 > 128;
    const lightInk = parseInt(got.ink.slice(1, 3), 16) > 128;
    ok(lightBg !== lightInk, `主题 × 平台：Windows / ${label} → 底色与字色成对（${got.ink} on rgb(${got.rgb})）`, got);
    await page.close();
  }
}

{
  const st = { ...STATE, config: { ...CONFIG, auto_hide: true } };
  const { page, errs } = await open('strip', { get_state: st });
  await page.waitForTimeout(1000);
  ok((await calls(page, 'set_collapsed')).some(c => c.args.value), '自动隐藏：空闲时收起');
  await page.evaluate(payload => window.__listeners.state({payload}), { ...st, collapsed: true });
  await page.mouse.move(8, 100);
  await page.evaluate(() => window.__listeners.cursor({payload:{inside:true,x:1,y:10}}));
  ok((await calls(page, 'set_collapsed')).some(c => !c.args.value), '自动隐藏：触及边缘展开');
  await page.evaluate(payload => window.__listeners.state({payload}), { ...st, settings_edit: false });
  const count = (await calls(page, 'set_collapsed')).length;
  await page.evaluate(() => window.__listeners.cursor({payload:{inside:false,x:-1,y:10}}));
  await page.waitForTimeout(740);
  ok((await calls(page, 'set_collapsed')).length === count && !errs.length, '设置打开时保持展开', errs);
  await page.close();
}

{
  const { page, errs } = await open('strip', { get_state: STATE });
  await page.setViewportSize({ width: 48, height: 680 });
  await page.evaluate(() => window.__listeners['edit-strip']({}));
  const a = await page.locator('[data-i="0"]').boundingBox();
  const b = await page.locator('[data-i="2"]').boundingBox();
  const dragToThird = async () => {
    await page.mouse.move(22, a.y + 24);
    await page.mouse.down();
    await page.mouse.move(22, b.y + 24, { steps: 8 });
  };
  await dragToThird();
  ok(await page.locator('[data-i="1"]').evaluate(n => n.style.transform !== '') &&
    !(await calls(page,'save_config')).length, '拖动让位期间不写配置');
  await page.keyboard.press('Escape');
  await page.mouse.up();
  ok(!(await calls(page,'save_config')).length, 'Esc 取消排序');
  await dragToThird();
  await page.mouse.up();
  ok((await calls(page,'save_config')).at(-1)?.args.cfg.buttons[2].id === 'maximize', '松手后按预览顺序保存');
  await page.click('.foot .x');
  ok((await calls(page,'save_config')).at(-1)?.args.cfg.hide_logo, '移除 Logo 写入配置');
  await page.evaluate(payload => window.__listeners.state({payload}), withCfg({ hide_logo: true }));
  await page.click('.foot .on');
  ok(await page.locator('.foot').isHidden(), '移除后释放底部空间');
  await page.locator('.dock-divider').click({button:'right'});
  ok((await calls(page,'dock_menu')).length === 1 && !errs.length, '无 Logo 仍可打开设置菜单', errs);
  await page.close();
}

{
  const { page } = await open('strip', { get_state: withCfg({ buttons: [] }, { pinned: [] }) });
  const animated = await page.evaluate(payload => {
    window.__listeners.state({ payload });
    return document.querySelector('[data-i="0"]').getAnimations().length > 0;
  }, withCfg({ buttons: CONFIG.buttons.slice(0, 1) }, { pinned: PINNED.slice(0, 1) }));
  ok(animated, '空栏添加第一个按钮也有入场动画');
  await page.close();
}

/* ---------------- 悬停提示窗口 ---------------- */
{
  const { page, errs } = await open('tip', { get_state: STATE, get_tip: '清理下载\n/home/me/bin/清理' });
  const first = await page.evaluate(() => document.querySelector('.tipbox')?.textContent);
  ok(first === '清理下载\n/home/me/bin/清理', '提示窗口：先拉到最近一条（第一条不丢）', first);
  ok(await page.evaluate(() => 'tip' in window.__listeners), '提示窗口：订阅了 tip 事件', null);
  await page.evaluate(() => window.__listeners.tip({ payload: '最大' }));
  ok(await page.evaluate(() => document.querySelector('.tipbox').textContent === '最大'), '提示窗口：收到事件后更新', null);
  ok(await page.evaluate(() => 'tip-hide' in window.__listeners), '提示窗口：订阅了 tip-hide 事件', null);
  await page.evaluate(() => window.__listeners['tip-hide']({ payload: null }));
  const leaving = await page.evaluate(() => ({
    cls: document.querySelector('.tipbox').className,
    text: document.querySelector('.tipbox').textContent,
  }));
  ok(leaving.cls.includes('leaving') && leaving.text === '最大', '提示窗口：先淡出（.leaving）再隐藏', leaving);
  await page.waitForFunction(
    () => document.querySelector('.tipbox').textContent === '',
    null,
    { timeout: 2000 },
  ).catch(() => {});
  ok(await page.evaluate(() => document.querySelector('.tipbox').textContent === ''),
    '提示窗口：淡出后清空内容', null);
  ok(errs.length === 0, '提示窗口：没有脚本报错', errs);
  await page.close();
}

/* Agent 状态直接进入条；悬浮卡只显示选中的来源。 */
const working = { id: 'codex:1', source: 'codex', title: '实现侧栏', cwd: '/repo/float', state: 'working', updatedAt: Date.now() };
const waiting = { ...working, id: 'codex:2', state: 'waiting', detail: '等待批准' };
const dsh = { ...working, id: 'dsh:1', source: 'dsh', title: 'DSH 任务', state: 'blocked' };
const sessionView = { sessions: [working, waiting, dsh], installed: [], disabled: false };
const cardState = { ...STATE, agents_open: true, agents_source: 'codex' };
{
  const win = { ...STATE, platform:'windows' };
  const {page,errs} = await open('settings', { get_state:win,agents_hooks_status:HOOKS });
  await page.setViewportSize({width:360,height:640});
  ok(await page.locator('.agents-config').isHidden(), '异步接入状态不串入通用页');
  await page.click('[data-tab="agents"]');
  const takeover = page.getByRole('switch', { name: '接管任务栏' });
  ok(await takeover.isVisible() && !(await takeover.isChecked()),
    'Windows：接管任务栏开关默认关闭', errs);
  await takeover.click();
  await page.waitForTimeout(80);
  ok((await calls(page, 'save_config')).at(-1)?.args.cfg.takeover_taskbar === true,
    '打开接管任务栏即时保存');
  await page.click('[data-tab="buttons"]');
  await page.click('[data-tab="agents"]');
  ok(await takeover.isChecked() && !errs.length, '切换分类保留接管选择', errs);
  await page.close();
}
{
  const row={id:'0x42',pid:789,title:'独立窗口',minimized:true};
  const {page,errs}=await open('agents',{get_state:{...cardState,platform:'windows',agents_source:'doubao'},
    get_agents:{sessions:[]},
    agent_windows:[['codex',row],['dsh',{...row,id:'0x55'}]]});
  const text=await page.locator('.agents').textContent();
  ok(await page.locator('.desktop-window').count()===0 && !text.includes('恢复窗口') && !text.includes('切换窗口'),
    '悬停小窗不列窗口行，也不出现「恢复窗口」「切换窗口」');
  ok(!(await calls(page,'agent_windows')).length,'悬停小窗不再轮询窗口清单');
  ok((await page.locator('.empty').textContent()).includes('仅识别独立窗口'),
    '无会话来源只提示点击图标切换窗口');
  ok(!errs.length,'去掉窗口行后没有脚本错误',errs);
  await page.close();
}
{
  const {page,errs}=await open('strip',{get_state:STATE,get_agents:sessionView,toggle_agent:true});
  const order=await page.evaluate(()=>{
    for(const source of ['codex','dsh','claude']){
      document.querySelector('[data-source='+source+']').dispatchEvent(new MouseEvent('mouseenter'));
    }
    return window.__calls.filter(c=>c.cmd==='show_agent_card').map(c=>c.args.source);
  });
  ok(order.join(',')==='codex,dsh,claude','快速划过同步请求预览，没有打开计时器',order);
  await page.locator('[data-source=codex]').click();
  const toggles=await calls(page,'toggle_agent');
  ok(toggles.length===1 && toggles[0].args.source==='codex', '单击 agent 图标切换 Agent 本体窗口', toggles);
  ok((await calls(page,'close_agents')).length===1,
    '切到本体窗口后收起我们自己的会话小窗', errs);
  ok(!errs.length, '单击 agent 图标没有脚本错误', errs);
  await page.close();
}
const emit = (page, name, payload) => page.evaluate(([name, payload]) => window.__listeners[name]({ payload }), [name, payload]);
{
  const { page, errs } = await open('strip', { get_state: STATE, get_agents: sessionView, preview_strip: [3, 144], set_cols: withCfg({ cols: 3 }) });
  ok(await page.locator('.source .app-name').count() === 3 && await page.locator('.source img').count() === 0, '未安装时使用应用名称，不使用内置图标');
  const stable = await page.evaluate(s => {
    const first = document.querySelector('.grid .tile');
    first.focus();
    for (let i = 0; i < 100; i++) {
      window.__listeners.state({ payload: { ...s, more_open: i % 2 === 0 } });
    }
    return first.isConnected && document.activeElement === first;
  }, STATE);
  ok(stable, '更多：连续切换 100 次保留网格与焦点');
  await page.setViewportSize({ width: 48, height: 650 });
  const codex = page.locator('[data-source=codex]');
  ok(await page.locator('.source').count() === 3 && await page.locator('.agent-todo').count() === 1,
    '三个来源，Agent 图标下有固定的待办入口');
  const order = await page.evaluate(() => {
    const cells = [...document.querySelectorAll('.grid > *')];
    return {
      todo: cells.findIndex(c => c.querySelector('.agent-todo')),
      lastSource: cells.map(c => !!c.querySelector('[data-source]')).lastIndexOf(true),
      firstPinned: cells.findIndex(c => c.classList.contains('cell')),
    };
  });
  ok(order.todo === order.lastSource + 1 && order.todo < order.firstPinned,
    'Agent 待办位于 Agent 图标下、普通按钮上', order);
  const dividers = await page.evaluate(() => {
    const cells = [...document.querySelectorAll('.grid > *')];
    return {
      count: cells.filter(c => c.classList.contains('group-start')).length,
      index: cells.findIndex(c => c.classList.contains('group-start')),
      firstPinned: cells.findIndex(c => c.classList.contains('cell')),
    };
  });
  ok(dividers.count === 1 && dividers.index === dividers.firstPinned,
    '侧栏只在 Agent 段与按钮之间留一条分割线', dividers);
  ok(await codex.getAttribute('data-status') === 'waiting' && await codex.locator('.badge').textContent() === '2', '同源聚合，等待优先');
  ok(await page.locator('[data-source=dsh]').getAttribute('data-status') === 'blocked', 'DSH 受阻');
  ok(await page.locator('.agent-todo .badge').textContent() === '1', 'Agent 待办只数等你确认的会话');
  await emit(page, 'agents', { sessions: [working] });
  ok(await codex.getAttribute('data-status') === 'working', '卡片关闭时更新状态点');
  await emit(page, 'agents', { sessions: [
    { ...working, id: 'codex:done', state: 'done' },
    { ...working, id: 'codex:old', state: 'unknown', history: true },
  ] });
  ok(await codex.getAttribute('data-status') === 'done' &&
    (await codex.getAttribute('aria-label')).includes('已完成'),
    '来源汇总不被历史行的 unknown 抢走，hook 的 done 仍是状态点');
  ok(await page.locator('.agent-todo .badge').isHidden(), '没有等待会话时待办角标隐藏');
  await emit(page, 'agents', sessionView);
  await page.locator('.agent-todo').click();
  const todoCall = (await calls(page, 'show_agent_todos')).at(-1);
  ok(todoCall && Number.isFinite(todoCall.args.offset),
    '点击 Agent 待办打开待办页并带上面板位置', todoCall);
  await codex.hover();
  ok((await calls(page, 'show_agent_card'))[0]?.args.source === 'codex', '悬停选择来源');
  await page.mouse.move(32, 600);
  await emit(page, 'agent-hover', true);
  await page.waitForTimeout(380);
  ok(!(await calls(page, 'close_agents')).length, '移入卡片不误关');
  await emit(page, 'agent-hover', false);
  await page.waitForTimeout(380);
  ok((await calls(page, 'close_agents')).length === 1, '移开后关闭');
  await page.locator('[data-source=claude]').click();
  ok((await calls(page, 'show_agent_card')).at(-1)?.args.source === 'claude', '无独立窗口时保留会话预览');
  await page.keyboard.press('Escape');
  await emit(page, 'state', {
    ...STATE,
    pinned: [...PINNED, ...PINNED, ...PINNED, ...PINNED, ...PINNED, ...PINNED],
  });
  await page.waitForTimeout(80);
  await page.mouse.move(4, 320);
  await page.mouse.down();
  await page.mouse.move(1, 320);
  await page.waitForTimeout(120);
  ok(!(await calls(page, 'set_cols')).length, '拖动途中不改配置');
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await page.waitForTimeout(150);
  ok((await calls(page, 'cancel_preview')).length === 1 && !(await calls(page, 'set_cols')).length, 'Esc 回滚不落盘');
  // 最后一帧移动尚未送达时，松手坐标也要参与吸附。
  await page.evaluate(() => {
    const grip = document.querySelector('.grab');
    grip.addEventListener('pointerdown', e => {
      grip.dispatchEvent(new PointerEvent('pointerup', { pointerId: e.pointerId, screenX: e.screenX - 96 }));
    }, { once: true });
  });
  await page.mouse.click(4, 320);
  await page.waitForTimeout(200);
  ok((await calls(page, 'preview_strip')).at(-1)?.args.width === 144 &&
    (await calls(page, 'set_cols')).at(-1)?.args.cols === 3, '快速松手按最终坐标吸附');
  const offsets = [];
  for (const width of [48, 62, 91, 96, 124, 144, 211, 240]) {
    await page.setViewportSize({ width, height: 650 });
    await emit(page, 'state', withCfg({ cols: Math.round(width / 48) }));
    offsets.push(await codex.evaluate(b => innerWidth - b.getBoundingClientRect().right));
  }
  ok(new Set(offsets).size === 1, '右侧第一图标距右边缘恒定', offsets);
  ok(!errs.length, '条没有脚本错误', errs);
  await page.close();
}
{
  const { page, errs } = await open('agents', { get_state: cardState, get_agents: sessionView });
  await page.setViewportSize({ width: 320, height: 344 });
  ok(await page.locator('.agent').count() === 2 &&
    await page.locator('.agent').nth(1).locator('.stx').textContent() === '等待批准', '卡片仅列当前来源，详情压进单行');
  ok(await page.locator('.count').count() === 0, '小窗右上角不显示会话数量');
  const compact = await page.evaluate(() => {
    const head = document.querySelector('.agents .head').getBoundingClientRect();
    const rows = [...document.querySelectorAll('.agents .agent')].map(row => {
      const box = row.getBoundingClientRect();
      const parts = [...row.children].map(n => n.getBoundingClientRect());
      return {
        h: box.height,
        spread: Math.max(...parts.map(p => p.top + p.height / 2)) -
          Math.min(...parts.map(p => p.top + p.height / 2)),
      };
    });
    return { headH: head.height, rows };
  });
  ok(compact.headH <= 28, '小窗标题栏压矮', compact);
  ok(compact.rows.every(r => r.h < 34 && r.spread < 2), '会话项一行，单行高度不超过 34', compact.rows);
  ok(await page.locator('.agent').first().evaluate(b => b.classList.contains('working')) &&
    await page.locator('.section-title').count() === 0,
    '会话按来源给的顺序展示，不按状态跳来跳去');
  const cardHead = await page.evaluate(() => ({
    buttons: [...document.querySelectorAll('.agents .head button')].map(b => b.textContent.trim()),
    foot: document.querySelectorAll('.agents .foot').length,
    close: [...document.querySelectorAll('.agents button')].some(b => b.textContent.trim() === '✕'),
  }));
  ok(cardHead.buttons.join(',') === '设置' && cardHead.foot === 0 && !cardHead.close,
    '会话小窗：右上角只有设置入口，关闭按钮与底栏已移除', cardHead);
  await page.locator('.agent').first().click();
  ok(!(await calls(page, 'focus_agent')).length && !(await calls(page, 'close_agents')).length,
    '没有准确标识的会话只读');
  await emit(page, 'state', { ...cardState, agents_source: 'dsh' });
  ok(await page.locator('.session-title').isVisible() && await page.locator('.session-title').textContent() === dsh.title, '切换来源刷新卡片');
  await page.locator('.agent').first().click();
  ok(await page.locator('.readonly-note').isVisible() && !(await calls(page,'focus_agent')).length &&
    !(await calls(page,'window_focus')).length, 'DSH CLI 不按标题或项目目录猜测窗口');
  await emit(page, 'state', { ...cardState, agents_source: 'claude' });
  ok((await page.locator('.empty').textContent()).includes('接入'), '未接入时提示设置');
  await emit(page, 'agents', { sessions: [], installed: [{ source: 'claude', events: ['SessionStart'] }], disabled: false });
  ok((await page.locator('.empty').textContent()).includes('还没收到会话事件') &&
    (await page.locator('.empty').textContent()).includes('也没读到本地历史会话'),
    '已接入但没有 hook 事件且没有历史时，提示新开会话');
  await emit(page, 'agents', sessionView);
  await emit(page, 'state', cardState);
  const long = { sessions: Array.from({ length: 50 }, (_, i) => ({ ...working, id: String(i), updatedAt: Date.now() })) };
  await emit(page, 'agents', long);
  await page.locator('.list').evaluate(l => { l.scrollTop = 150; });
  await emit(page, 'agents', long);
  ok(await page.locator('.list').evaluate(l => l.scrollTop) === 150, '会话刷新保留滚动');
  const age = page.locator('[data-at]').first();
  const before = await age.textContent();
  await page.waitForTimeout(3100);
  ok(await age.textContent() !== before, '相对时间独立更新');
  await page.click('.agents .head .icon');
  ok((await calls(page, 'open_settings')).length === 1 && !(await calls(page, 'list_windows')).length, '可进入设置，不查询普通窗口');
  ok(!errs.length, '卡片没有脚本错误', errs);
  await page.close();
}
/* ---------------- Agents 面板进入动效 ---------------- */
{
  const closed = { ...cardState, agents_open: false };
  const { page, errs } = await open('agents', { get_state: closed, get_agents: sessionView });
  const anim = await page.evaluate((open) => {
    window.__listeners.state({ payload: open });
    const wrap = document.querySelector('.agents');
    const row = document.querySelector('.agent');
    return { enter: wrap.classList.contains('enter'),
      panel: getComputedStyle(wrap).animationName,
      row: row ? getComputedStyle(row).animationName : '' };
  }, cardState);
  ok(anim.enter && anim.panel.includes('panel-in') && anim.row.includes('row-in'),
    'Agents 面板：打开时有进入动画，会话行有错开动画', anim);
  ok(errs.length === 0, 'Agents 面板动效：没有脚本报错', errs);
  await page.close();
}
{
  const st = { ...STATE, agents_open: true, agents_source: 'workbuddy' };
  const { page, errs } = await open('agents', {
    get_state: st,
    get_agents: { sessions: [], installed: [], disabled: true, storeAvailable: { workbuddy: false } },
  });
  const note = await page.locator('.empty').textContent();
  ok(note === '未检测到 WorkBuddy 的本地会话库。', '本地会话库缺失时提示具体来源', note);
  ok(!errs.length, '本地会话来源空状态没有脚本报错', errs);
  await page.close();
}
{
  const many = {
    sessions: Array.from({ length: 50 }, (_, i) => ({
      ...working, id: 'codex:page-' + i, title: '会话 ' + i, updatedAt: Date.now() - i,
    })),
    installed: [], disabled: false,
  };
  const { page, errs } = await open('agents', { get_state: cardState, get_agents: many });
  ok(await page.locator('.agent').count() === 20, '会话列表首屏只渲染 20 条');
  await page.click('.load-more');
  ok(await page.locator('.agent').count() === 40, '点加载更多再渲染 20 条');
  await page.click('.load-more');
  ok(await page.locator('.agent').count() === 50 && await page.locator('.load-more').count() === 0,
    '加载到 50 条后隐藏加载更多');
  ok(!errs.length, '分页加载没有脚本报错', errs);
  await page.close();
}
{
  const wb = { ...working, id: 'workbuddy:1', source: 'workbuddy', agent: 'WorkBuddy', title: 'WorkBuddy 会话', state: 'unknown', cwd: '/repo/wb', detail: null };
  const { page, errs } = await open('agents', {
    get_state: { ...cardState, agents_source: 'workbuddy' },
    get_agents: { sessions: [wb], installed: [], disabled: false, storeAvailable: { workbuddy: true } },
  });
  ok(await page.locator('.agent').count() === 1 &&
    await page.locator('.agent .dot').count() === 0 && await page.locator('.agent .stx').count() === 0,
    'WorkBuddy 本地会话不画未知状态点和「未知」字样');
  ok((await page.locator('.readonly-note').textContent()).includes('没有实时状态'),
    'WorkBuddy 列表注明本地库没有实时状态');
  ok(!(await page.locator('.agent').first().getAttribute('title')).includes('未知'),
    'WorkBuddy 的 tooltip 也不再写「未知」');
  ok(!errs.length, 'WorkBuddy 列表没有脚本错误', errs);
  await page.close();
}
{
  const live = { ...working, id: 'codex:live', source: 'codex', state: 'working', title: '实时会话', updatedAt: Date.now() };
  const old = {
    ...working, id: 'codex:old', source: 'codex', state: 'unknown', title: '历史会话',
    updatedAt: Date.now() - 86400000, history: true,
  };
  const { page, errs } = await open('agents', {
    get_state: cardState,
    get_agents: { sessions: [live, old], installed: [{ source: 'codex', events: ['SessionStart'] }], disabled: false },
  });
  const histRow = page.locator('.agent').filter({ hasText: '历史会话' });
  ok(await page.locator('.agent').count() === 2 && await histRow.count() === 1, 'hook 会话与历史会话同列');
  ok(await histRow.locator('.dot').count() === 0 && await histRow.locator('.stx').count() === 0,
    '历史会话不画未知状态点和「未知」字样');
  ok(!(await histRow.getAttribute('title')).includes('未知'), '历史会话的 tooltip 也不写「未知」');
  ok(await page.locator('.agent').filter({ hasText: '实时会话' }).locator('.dot').count() === 1,
    '有 hook 状态的同一来源会话仍显示状态点');
  ok((await page.locator('.readonly-note').textContent()).includes('含本地历史会话'),
    '列表底部说明含本地历史会话');
  await emit(page, 'agents', { sessions: [old], installed: [], disabled: false });
  ok((await page.locator('.readonly-note').textContent()).includes('尚未接入 hook'),
    '只有历史会话时仍提示 hook 未接入');
  ok(!errs.length, '历史会话列表没有脚本错误', errs);
  await page.close();
}
{
  const { page, errs } = await open('agents', {
    get_state: { ...cardState, agents_todo: true },
    get_agents: sessionView,
  });
  ok(await page.locator('.agent').count() === 1 &&
    await page.locator('.session-title').textContent() === waiting.title &&
    await page.locator('h1').textContent() === 'Agent 待办' &&
    await page.locator('.count').count() === 0,
    '待办页只列全部来源里等你确认的会话，不显示数量');
  ok(await page.locator('.agent .src').count() === 1, '待办是混合来源列表，单行仍保留来源名');
  ok(await page.locator('.desktop-window').count() === 0, '待办页不混入窗口列表');
  await emit(page, 'agents', { sessions: [working], installed: [], disabled: false });
  ok((await page.locator('.empty').textContent()).includes('没有需要你处理'), '待办页空状态说明什么会话会出现在这里');
  ok(!errs.length, '待办页没有脚本错误', errs);
  await page.close();
}
{
  const oldWaiting = { ...waiting, id: 'codex:old-waiting', title: '超过展示上限的待办' };
  const view = {
    sessions: Array.from({ length: 50 }, (_, i) => ({
      ...working, id: 'codex:shown-' + i, title: '展示会话 ' + i,
    })),
    todoSessions: [oldWaiting],
    installed: [], disabled: false,
  };
  const { page, errs } = await open('agents', {
    get_state: { ...cardState, agents_todo: true },
    get_agents: view,
  });
  ok(await page.locator('.agent').count() === 1 &&
    await page.locator('.session-title').textContent() === oldWaiting.title,
    '待办使用未按展示上限截断的 waiting 集合');
  ok(!errs.length, '待办未截断集合没有脚本错误', errs);
  await page.close();
}
{
  const touch = { ...STATE, config: { ...CONFIG, mode: 'touch' } };
  const { page, errs } = await open('strip', {
    get_state: touch,
    get_agents: { sessions: [], installed: [], disabled: false },
  });
  await page.evaluate(() => {
    document.querySelector('[data-source="codex"]')
      .dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch' }));
  });
  await page.waitForTimeout(620);
  ok((await calls(page, 'show_agent_card')).at(-1)?.args.source === 'codex',
    '触摸模式：长按 Agent 图标打开会话小窗');
  await page.evaluate(() => {
    document.querySelector('[data-source="codex"]')
      .dispatchEvent(new MouseEvent('click', { bubbles: true }));
  });
  await page.waitForTimeout(50);
  ok(!(await calls(page, 'toggle_agent')).length, '触摸模式：长按松手不切换本体窗口');
  ok(errs.length === 0, '触摸模式：长按没有脚本报错', errs);
  await page.close();
}
/* ---------------- 条按内容收紧、上下居中、没有白边 ---------------- */
{
  const dark = { ...STATE, platform: 'windows', config: { ...CONFIG, theme: 'dark' } };
  const { page, errs } = await open('strip', {
    get_state: dark,
    get_agents: { sessions: [], installed: [], disabled: false },
  });
  await page.waitForTimeout(150);
  const fit = await calls(page, 'set_strip_fit');
  const box = await page.evaluate(() => {
    const s = document.querySelector('.strip').getBoundingClientRect();
    return {
      h: s.height, top: s.top, vh: innerHeight,
      shadow: getComputedStyle(document.querySelector('.strip')).boxShadow,
      border: getComputedStyle(document.querySelector('.strip')).borderTopWidth,
    };
  });
  const last = fit.at(-1)?.args.height;
  ok(fit.length >= 1 && last > 0 && last <= dark.work.h,
    '条：按内容高度回报给 Rust（不超过可用高度）', fit);
  ok(box.h < box.vh - 20 && Math.abs(box.top + box.h / 2 - box.vh / 2) < 2,
    '条：内容不够撑满时自动收缩并上下居中', box);
  ok(box.shadow === 'none' && box.border === '0px',
    '条：外框与深色模式的白边都去掉了', box);
  ok(errs.length === 0, '条：收紧后没有脚本报错', errs);
  await page.close();
}

/* ---------------- Agent 目录与来源列表 ---------------- */
{
  const APPS = [
    { id: 'codex', name: 'Codex', session: true, localSessions: false, installed: true, running: true },
    { id: 'claude', name: 'Claude Code', session: true, localSessions: false, installed: false, running: false },
    { id: 'dsh', name: 'DSH', session: true, localSessions: true, installed: true, running: false },
    { id: 'workbuddy', name: 'WorkBuddy', session: true, localSessions: true, installed: true, running: true },
    { id: 'qoder', name: 'Qoder', session: true, localSessions: true, installed: true, running: false },
    { id: 'doubao', name: '豆包', session: false, localSessions: false, installed: false, running: false },
  ];
  const installed = withCfg({ show_installed_agents: true }, { agent_apps_status: APPS, config_gen: 1 });
  const { page, errs } = await open('strip', {
    get_state: STATE,
    get_agents: { sessions: [], installed: [], disabled: false },
    agent_apps_status: APPS,
    save_config: installed,
  });
  await page.waitForTimeout(150);
  const info = await page.evaluate(() => ({
    sources: [...document.querySelectorAll('[data-source]')].map((b) => b.dataset.source),
    wbStatus: document.querySelector('[data-source="workbuddy"]')?.dataset.status,
    wbText: document.querySelector('[data-source="workbuddy"] .app-name')?.textContent,
    label: document.querySelector('[data-source="workbuddy"]')?.getAttribute('aria-label'),
  }));
  ok(info.sources.join(',') === 'codex,workbuddy',
    'Agent：默认只显示正在运行的 Agent', info.sources);
  ok(info.wbStatus === 'open' && info.wbText === 'WorkBuddy' && info.label.includes('已打开'),
    'Agent：会话来源显示应用名与已打开状态', info);
  await page.evaluate(() => window.__listeners['toggle-installed-agents']({}));
  await page.waitForTimeout(100);
  const after = await page.evaluate(() => ({
    sources: [...document.querySelectorAll('[data-source]')].map((b) => b.dataset.source),
  }));
  ok(after.sources.join(',') === 'codex,dsh,workbuddy,qoder',
    'Agent：右键菜单打开「显示已安装的 Agent」后把已安装的也列出来', after.sources);
  ok((await calls(page, 'save_config')).at(-1)?.args.cfg.show_installed_agents === true,
    'Agent：显示已安装开关写回配置');
  ok(errs.length === 0, 'Agent：没有脚本报错', errs);
  await page.close();
}
{
  const allClosed = [
    { id: 'codex', name: 'Codex', session: true, installed: true, running: false },
    { id: 'claude', name: 'Claude Code', session: true, installed: true, running: false },
    { id: 'dsh', name: 'DSH', session: true, installed: true, running: false },
  ];
  const { page, errs } = await open('strip', {
    get_state: withCfg({ show_installed_agents: true }),
    get_agents: sessionView,
    agent_apps_status: allClosed,
  });
  await page.waitForTimeout(150);
  ok(await page.locator('.agent-todo').count() === 0 && await page.locator('.source').count() > 0,
    'Agent 全部关闭后隐藏待办入口（已安装的图标仍在）');
  ok(errs.length === 0, '隐藏待办入口没有脚本报错', errs);
  await page.close();
}

/* ---------------- Windows 悬停提示立刻出现 ---------------- */
{
  const st = { ...STATE, platform: 'windows' };
  const { page, errs } = await open('strip', { get_state: st });
  const center = await page.locator('.cell[data-i="0"] .tile').evaluate((el) => {
    const r = el.getBoundingClientRect();
    return { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 };
  });
  await page.locator('.cell[data-i="0"] .tile').dispatchEvent('mouseover', center);
  const tips = await calls(page, 'show_tip');
  ok(tips.length === 1 && tips[0].args.text === '最大',
    'Windows：鼠标移到按钮上立刻弹出提示（DOM hover，不等轮询）', tips);
  const winGhost = await page.evaluate(() => {
    const g = document.querySelector('.strip .ghost');
    const t = document.querySelector('.cell[data-i="0"] .tile');
    if (!g || !t) return null;
    const a = g.getBoundingClientRect(), b = t.getBoundingClientRect();
    return { on: g.classList.contains('on'), dx: Math.round(a.left - b.left), dy: Math.round(a.top - b.top) };
  });
  ok(winGhost && winGhost.on && Math.abs(winGhost.dx) <= 1 && Math.abs(winGhost.dy) <= 1,
    'Windows：DOM hover 驱动高亮跟随块', winGhost);
  const hidesBefore = (await calls(page, 'hide_tip')).length;
  await page.locator('.cell[data-i="0"] .tile').dispatchEvent('mouseout');
  ok((await calls(page, 'hide_tip')).length === hidesBefore + 1, 'Windows：移开立刻收起提示');
  ok(await page.evaluate(() => !document.querySelector('.strip .ghost').classList.contains('on')),
    'Windows：移开后高亮跟随块收起', null);
  // 重绘会换掉按钮；指针没动时也要按最后位置把高亮补回来（Windows 没有 cursor 轮询）。
  await page.locator('.cell[data-i="0"] .tile').dispatchEvent('mouseover', center);
  await page.evaluate((payload) => window.__listeners.state({ payload }), { ...st, config_gen: 1 });
  const restored = await page.evaluate(() => {
    const g = document.querySelector('.strip .ghost');
    const t = document.querySelector('.cell[data-i="0"] .tile');
    if (!g || !t) return null;
    const a = g.getBoundingClientRect(), b = t.getBoundingClientRect();
    return { on: g.classList.contains('on'), dx: Math.round(a.left - b.left), dy: Math.round(a.top - b.top) };
  });
  ok(restored && restored.on && Math.abs(restored.dx) <= 1 && Math.abs(restored.dy) <= 1,
    'Windows：重绘后指针不动，高亮仍恢复到按钮上', restored);
  ok(errs.length === 0, 'Windows 悬停：没有脚本报错', errs);
  await page.close();
}

await browser.close();
console.log(`\n${checks - failed}/${checks} 通过`);
process.exit(failed ? 1 : 0);
