/* SoulFloat 前端：按窗口角色渲染贴边条、「更多」弹层、提示条或设置界面。
   几何一律来自 Rust 的 core 层（条的位置、列数吸附、更多弹层位置），这里只按结果画。 */
const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
const listen = tauri.event.listen;
const label = tauri.window.getCurrentWindow().label;
document.body.dataset.role = label;
const root = document.getElementById('root');

let state = null;
let onStripSave;

/** 订阅事件；返回是否订阅成功，供就绪回报用。 */
async function subscribe(event, handler) {
  try {
    await listen(event, handler);
    return true;
  } catch (err) {
    console.error(err);
    return false;
  }
}

/** 告诉 Rust「这个窗口加载完了、事件通道通不通」，日志里能直接看到。 */
async function reportReady(role, events) {
  try {
    await invoke('frontend_ready', { role, events });
  } catch (err) {
    console.error(err);
  }
}

function el(tag, props = {}, children = []) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === 'text') node.textContent = v;
    // className 必须走属性赋值：setAttribute('className') 只会造出一个无用属性，CSS 选不中
    else if (k === 'className' || k === 'class') node.className = v;
    else if (k.startsWith('on')) node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v);
  }
  for (const c of [].concat(children)) {
    if (c) node.appendChild(typeof c === 'string' ? document.createTextNode(c) : c);
  }
  return node;
}

/* ---------------- 图标与按钮外观 ---------------- */
// 图标路径为随应用打包的 Lucide 子集，不从配置读取 SVG。
const ID_CAP = { esc: 'Esc', tab: 'Tab', f5: 'F5', f11: 'F11', ctrl: 'Ctrl', alt: 'Alt', shift: 'Shift' };
const svg = name => '<svg viewBox="0 0 24 24" aria-hidden="true">' + DOCK_ICONS[name] + '</svg>';

function capEl(text) {
  return el('span', { className: 'cap', 'data-l': String(Math.min([...text].length, 6)), 'data-full': text, text });
}

/**
 * 键帽放不下时收成「一个字 + 一个点」，而不是 CSS 的省略号（那是三个点）。
 * 40 宽的格子里三个点正好等于一个字，看起来像只显示了半个名字。
 *
 * 只能量着来：字号跟着档位（sm/md/lg/xl）与触摸模式变，CSS 里写死宽度会失配。
 * `data-full` 存原文，截断后的文本会写回 textContent，所以每次都要从原文重新算。
 */
function fitCaps(scope) {
  // 每轮先批量读宽度，再统一写入，避免每删一个字就触发全栏布局。
  let pending = [...scope.querySelectorAll('.cap[data-full], .nm[data-full]')]
    .map(node => ({ node, chars: [...node.dataset.full] }));
  while (pending.length) {
    const clipped = pending.filter(({ node }) => node.clientWidth && node.scrollWidth > node.clientWidth + 0.5);
    pending = [];
    for (const { node, chars } of clipped) {
      if (chars.length <= 1) {
        node.textContent = chars.join('');
        continue;
      }
      chars.pop();
      node.textContent = chars.join('') + '·';
      pending.push({ node, chars });
    }
  }
}

/** 显示名：用户起的名称优先；自定义项没起名时显示参数里最有辨识度的部分。 */
function displayName(v) {
  const base = (state.actions.find((a) => a.id === v.id) || {}).label;
  if (v.label !== base || !v.arg) return v.label;
  if (v.id === 'hotkey') return v.arg;
  let a = v.arg;
  if (v.id === 'openUrl') a = a.replace(/^https?:\/\//, '');
  else if (v.id === 'runScript' || v.id === 'runApp') a = a.split(/[\\/]/).filter(Boolean).pop() || a;
  return a.length > 12 ? a.slice(0, 12) + '·' : a;
}

function glyph(v) {
  const category = v.category || state.actions.find(a => a.id === v.id)?.category || '自定义';
  const g = el('span', { className: 'glyph', 'data-category': category });
  if (v.id === 'hotkey' && v.keys) {
    const t = v.keys.replace(/\s/g, '');
    if ([...t].length <= 5) { g.appendChild(capEl(t)); return g; }
  }
  if (ID_CAP[v.id]) { g.appendChild(capEl(ID_CAP[v.id])); return g; }
  if (Object.hasOwn(DOCK_ICONS, v.id)) { g.innerHTML = svg(v.id); return g; }
  g.appendChild(capEl([...displayName(v)].slice(0, 3).join('')));
  return g;
}

function tip(v) {
  let s = displayName(v);
  if (v.keys && !s.includes(v.keys)) s += ' · ' + v.keys;
  // 退出应用靠系统按键，名字里看不出是按 ⏎ 还是 ⌘Q，提示里直接写出来
  if (v.id === 'quitApp') s += state.platform === 'macos' ? ' · ⌘Q' : ' · Alt+F4';
  // 脚本：名字下面再带一行「录入内容的前 20 个字符」，光看截断后的文件名认不出是哪个脚本
  if (v.id === 'runScript' && v.arg) {
    const head = [...v.arg].slice(0, 20).join('');
    if (head) s += '\n' + head;
  }
  if (v.unsupported) s += '（本平台不支持）';
  return s;
}

/** 主题、动效、模式、按键档位。系统开了「减弱动态效果」时，动效一律关。 */
function applyConfig(s) {
  const c = s.config;
  if (c.theme === 'auto') document.documentElement.removeAttribute('data-theme');
  else document.documentElement.dataset.theme = c.theme;
  const reduce = window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches;
  document.body.dataset.motion = c.motion && !reduce ? 'on' : 'off';
  document.body.dataset.mode = c.mode;
  document.body.dataset.size = c.size || 'md';
  // 平台决定底色浓度：Windows 未必有系统玻璃，底色要更实，否则字压在壁纸上读不清
  if (s.platform) document.body.dataset.platform = s.platform;
  document.body.dataset.names = s.show_names ? '1' : '0';
}

/** UI 动效开关：关掉后只保留状态变化，不做位移（由 applyConfig 写入 body[data-motion]）。 */
const animationsOn = () => document.body.dataset.motion === 'on';

function flash(node, cls) {
  node.classList.remove('ok', 'bad');
  void node.offsetWidth;
  node.classList.add(cls);
  setTimeout(() => node.classList.remove(cls), 500);
}

async function toast(message, ok) {
  try {
    await invoke('show_toast', { message, ok });
  } catch (e) {
    console.error(e);
  }
}

/* ---------------- 悬停提示 ----------------
   条只有一列宽，提示画不下：Rust 单独开一个窗口放在条左边。
   窗口尺寸必须一次给准（内容会被窗口裁掉、提示窗口又不能滚动），所以先在条里量一遍：
   宽度按「不换行」量出自然宽，夹进 state.tip_min_w / tip_max_w，再按这个宽度量高度。
   短提示（「最大」）就该只占「最大」那么宽，不该是一条 300 宽的长条。 */
let tipMeasurer = null;
function measureTip(text) {
  if (!tipMeasurer) {
    tipMeasurer = el('div', { className: 'tipbox' });
    tipMeasurer.style.cssText = 'position:fixed;left:-9999px;top:0;visibility:hidden;pointer-events:none';
    document.body.appendChild(tipMeasurer);
  }
  // 上下限只认 Rust 给的（core::TIP_MIN_W / TIP_MAX_W）。拿不到就不夹——
  // Rust 的 tip_rect 会再夹一次，前端不留第二份常量
  const min = state.tip_min_w ?? 0;
  const max = state.tip_max_w ?? Infinity;
  tipMeasurer.textContent = text;
  // 第一步：不换行量自然宽
  tipMeasurer.style.whiteSpace = 'pre';
  tipMeasurer.style.width = 'max-content';
  tipMeasurer.style.maxWidth = 'none';
  const natural = tipMeasurer.offsetWidth;
  const w = Math.min(Math.max(Math.ceil(natural), min), max);
  // 第二步：按定下来的宽度量高度（回到 .tipbox 自己的 pre-wrap，长文本该换行就换行）
  tipMeasurer.style.whiteSpace = '';
  tipMeasurer.style.maxWidth = '';
  tipMeasurer.style.width = w + 'px';
  return { w, h: tipMeasurer.offsetHeight };
}

function showTipText(text, node) {
  if (!text) return;
  const r = node.getBoundingClientRect();
  // 条会按内容上下收缩，窗口本身比条高时要按「条顶」算，不能按窗口顶算。
  const host = node.closest('.strip');
  const top = host ? host.getBoundingClientRect().top : 0;
  const { w, h } = measureTip(text);
  invoke('show_tip', { text, offsetY: r.top - top + r.height / 2, width: w, height: h }).catch(() => {});
}

function hideTip() {
  invoke('hide_tip').catch(() => {});
}

/**
 * 给条上的按钮标上悬停提示文本。
 * 不用 pointerenter：条是不抢焦点的 NSPanel，WebKit 在非 key 窗口里根本不派发 hover，
 * 所以由 Rust 的全局鼠标监听推 `cursor` 事件过来，再用 elementFromPoint 找按钮。
 */
function setTip(node, text) {
  node.dataset.tip = text;
  return node;
}

/** 执行一个按钮。失败必须看得见：闪红并弹提示条，不藏在日志里。 */
async function runItem(v, node) {
  try {
    await invoke('run_action', { id: v.id, arg: v.arg ?? null });
    flash(node, 'ok');
  } catch (err) {
    flash(node, 'bad');
    await toast(String(err), false);
  }
}

/** 基于当前配置改一份再保存；保存成功后 Rust 会把新状态广播给所有窗口。 */
async function saveCfg(mutate) {
  const cfg = structuredClone(state.config);
  mutate(cfg);
  try {
    // 带上克隆时那一版配置的版本号：Rust 对不上就拒绝覆盖（外部改过配置）
    const saved = await invoke('save_config', { cfg, baseGen: state.config_gen });
    if (onStripSave) {
      if (saved?.config_gen > state.config_gen) onStripSave({ payload: saved });
    } else state = saved;
    return true;
  } catch (err) {
    await toast('保存失败：' + String(err), false);
    return false;
  }
}

const isCustom = (id) => state.custom_actions.includes(id);
const sameBtn = (a, b) => a.id === b.id && (a.arg ?? null) === (b.arg ?? null);

/** 从条上拿掉：自定义项挪进「更多」，不丢；内置项自动回到「更多」。 */
function unpin(cfg, i) {
  const [b] = cfg.buttons.splice(i, 1);
  if (b && isCustom(b.id)) cfg.extras.push(b);
}

/** 从「更多」放到条上。 */
function pin(cfg, v) {
  const ex = cfg.extras.findIndex((x) => sameBtn(x, v));
  if (ex >= 0) cfg.buttons.push(cfg.extras.splice(ex, 1)[0]);
  else cfg.buttons.push({ id: v.id });
}

/* ---------------- 设置与添加小框共用的小控件 ---------------- */
/** 分段选择的滑块：量真实按钮，把浅色块滑到选中项下面。 */
function positionSegPill(seg) {
  const pill = seg.querySelector(':scope > .seg-pill');
  const on = seg.querySelector(':scope > button.on');
  if (!pill) return;
  if (!on || !on.offsetWidth) {
    pill.style.width = '0px';
    return;
  }
  pill.style.width = on.offsetWidth + 'px';
  pill.style.height = on.offsetHeight + 'px';
  pill.style.transform = 'translate(' + on.offsetLeft + 'px,' + on.offsetTop + 'px)';
}

function seg(opts, val, onPick) {
  const d = el('div', { className: 'seg' });
  d.appendChild(el('span', { className: 'seg-pill', 'aria-hidden': 'true' }));
  const buttons = opts.map(([v, t]) => {
    const b = el('button', { text: t, onclick: () => { d.setValue(v); onPick(v); } });
    d.appendChild(b);
    return { v, b };
  });
  d.setValue = (next) => {
    for (const { v, b } of buttons) {
      const on = String(v) === String(next);
      b.className = on ? 'on' : '';
      b.setAttribute('aria-pressed', String(on));
    }
    positionSegPill(d);
    // 新建的控件可能还没插进文档，等布局完成后按真实宽度再摆一次。
    requestAnimationFrame(() => positionSegPill(d));
  };
  d.setValue(val);
  return d;
}
window.addEventListener('resize', () => {
  for (const node of document.querySelectorAll('.seg')) positionSegPill(node);
});

/** 组合键录入框：点一下进入录入，按下的组合键直接写进 draft.arg。设置页与添加小框共用。 */
function hotkeyRecorder(draft) {
  const rec = el('div', { className: 'rec', tabindex: '0' });
  const draw = () => {
    rec.replaceChildren();
    if (!draft.arg) { rec.textContent = '点这里，然后按下想要的组合键'; return; }
    draft.arg.split('+').forEach((p, i) => {
      if (i) rec.appendChild(document.createTextNode('+'));
      rec.appendChild(capEl(p));
    });
  };
  rec.addEventListener('click', () => { rec.classList.add('live'); rec.focus(); if (!draft.arg) rec.textContent = '等待按键…'; });
  rec.addEventListener('blur', () => rec.classList.remove('live'));
  rec.addEventListener('keydown', (e) => {
    e.preventDefault();
    const k = keyOf(e);
    if (!k) return;
    const mods = [];
    if (e.ctrlKey) mods.push('Ctrl');
    if (e.metaKey) mods.push(state.platform === 'macos' ? 'Cmd' : 'Win');
    if (e.altKey) mods.push('Alt');
    if (e.shiftKey) mods.push('Shift');
    draft.arg = [...mods, k].join('+');
    draw();
  });
  draw();
  return rec;
}

/** 自定义动作的录入区：类型切换 + 名称 + 参数。返回 [类型切换, 名称框, 参数区]。 */
function customFields(draft, onKind) {
  const kindSeg = seg(KINDS, draft.kind, (v) => { draft.kind = v; draft.arg = ''; onKind(); });
  const nameIn = el('input', { type: 'text', placeholder: '名称（可空）', value: draft.name });
  nameIn.addEventListener('input', () => { draft.name = nameIn.value; });
  let body;
  if (draft.kind === 'hotkey') {
    body = el('div', {}, [el('label', { className: 'l', text: '组合键' }), hotkeyRecorder(draft)]);
  } else {
    const [name, ph] = KIND_HINT[draft.kind];
    const inp = el('input', { type: 'text', placeholder: ph, value: draft.arg });
    inp.addEventListener('input', () => { draft.arg = inp.value; });
    body = el('div', {}, [el('label', { className: 'l', text: name }), inp]);
  }
  return [kindSeg, nameIn, body];
}

/* ---------------- 贴边条 ---------------- */
const STATES = { waiting: '等你确认', blocked: '受阻', working: '工作中', unknown: '未知', idle: '空闲', done: '已完成' };
// 老版本后端没有 agent_apps 字段时的兜底；新后端以 state.agent_apps 为准。
const FALLBACK_AGENTS = [
  { id: 'codex', name: 'Codex', session: true, localSessions: false },
  { id: 'claude', name: 'Claude Code', session: true, localSessions: false },
  { id: 'dsh', name: 'DSH', session: true, localSessions: true },
];

function agentCatalog() {
  return Array.isArray(state?.agent_apps) && state.agent_apps.length ? state.agent_apps : FALLBACK_AGENTS;
}

function agentMeta(id) {
  return agentCatalog().find(a => a.id === id) || { id, name: id, session: false };
}

function agentName(id) {
  return agentMeta(id).name;
}

function sessionsOf(view, source) {
  return (view?.sessions || []).filter(s => s.source === source);
}

async function watchAgents(update) {
  let received = false;
  const ok = await subscribe('agents', e => { received = true; update(e.payload); });
  try {
    const initial = await invoke('get_agents');
    if (!received) update(initial);
  } catch (error) {
    if (!received) update({ error: String(error) });
  }
  return ok;
}

async function renderStrip() {
  state = await invoke('get_state');
  let edit = false;

  const strip = el('div', { className: 'strip' });
  const grab = el('div', { className: 'grab', 'aria-label': '拖动改宽度' });
  const wtag = el('div', { className: 'wtag' });
  const ghost = el('div', { className: 'ghost', 'aria-hidden': 'true' });
  const grid = el('div', { className: 'grid' });
  const foot = el('div', { className: 'foot' });
  const edge = el('button', { className: 'edge', 'aria-label': '展开灵魂侧边栏' });
  const divider = el('div', { className: 'dock-divider' });
  strip.append(grab, wtag, ghost, grid, divider, foot, edge);
  root.appendChild(strip);

  let hideTimer, menuOpen = false, inside = false;
  let gd = null;
  let sliding, closing = false;
  const motion = () => document.body.dataset.motion === 'on';
  const offset = () => 'translateX(calc(100% - ' + (state.config.mode === 'touch' ? 12 : 4) + 'px))';
  function reveal() {
    if (!motion()) { sliding?.cancel(); return; }
    const from = sliding ? getComputedStyle(strip).transform : offset();
    sliding?.cancel();
    sliding = strip.animate([{ transform: from }, { transform: 'none' }],
      { duration: 210, easing: 'cubic-bezier(.2,.8,.25,1)' });
    sliding.onfinish = () => { sliding = null; };
  }
  function scheduleHide() {
    clearTimeout(hideTimer);
    if (state.collapsed) return;
    if (!state.config.auto_hide || inside || edit || menuOpen ||
        state.settings_edit != null || state.agents_open || state.more_open || gd || drag) {
      if (closing) { closing = false; reveal(); }
      return;
    }
    if (closing) return;
    hideTimer = setTimeout(async () => {
      hideTip();
      closing = true;
      if (motion()) {
        sliding = strip.animate([{ transform: 'none' }, { transform: offset() }],
          { duration: 180, easing: 'ease-in', fill: 'forwards' });
        try { await sliding.finished; } catch { return; }
      }
      if (!closing) return;
      try { await invoke('set_collapsed', { value: true }); }
      catch (err) { closing = false; reveal(); console.error(err); }
    }, 650);
  }
  function pointer(entered) {
    if (entered === inside && !state.collapsed) return;
    inside = entered;
    if (entered && state.collapsed) invoke('set_collapsed', { value: false }).catch(console.error);
    scheduleHide();
  }
  edge.addEventListener('click', () => {
    inside = false;
    invoke('set_collapsed', { value: false }).catch(console.error);
  });
  root.addEventListener('pointerenter', e => { if (e.pointerType !== 'touch') pointer(true); });
  root.addEventListener('pointerleave', () => pointer(false));
  function syncDock() {
    const wasHidden = strip.classList.contains('collapsed');
    strip.classList.toggle('collapsed', !!state.collapsed);
    if (state.collapsed) {
      closing = false;
      sliding?.cancel();
      sliding = null;
      hideGhost();
      ghostTarget = null;
      ghostSeen = false;
    } else if (wasHidden) reveal();
    if (state.collapsed && inside) pointer(true);
    else scheduleHide();
  }

  function setEdit(v) {
    // 状态没变就不重画：条外的点击会频繁推过来，重画会把 grid 的滚动位置打回顶部
    if (edit === v) return;
    dismiss();
    edit = v;
    scheduleHide();
    hideTip();
    paint();
  }

  let drag = null;
  let pressTimer = null;
  let pressFired = false;
  // 当前悬停的按钮。paint() 会把按钮整棵换掉，所以重画时必须清掉，否则会指着已经不存在的元素
  let hoverEl = null;
  // 当前高亮的元素（按钮或拖宽条）。条是非 key 面板，CSS :hover 不生效，只能自己加类
  let hotEl = null;
  // 高亮跟随块当前贴着的按钮和它是否已经量过位置；paint() 重建按钮后要重新量。
  let ghostTarget = null;
  let ghostSeen = false;
  // 最后一次知道的光标位置（相对本窗口）：paint() 之后按它补一次悬停，指针不动也能恢复。
  let lastPointer = null;

  function hideGhost() {
    ghost.classList.remove('on');
  }

  /** 把高亮块摆到按钮的真实矩形上。位置与尺寸都由格子本身决定，CSS 只负责补间。 */
  function placeGhost(tile, instant = false) {
    if (!tile || !tile.isConnected) {
      hideGhost();
      ghostTarget = null;
      return;
    }
    const box = strip.getBoundingClientRect();
    const r = tile.getBoundingClientRect();
    if (instant || !ghostSeen) ghost.classList.add('instant');
    ghost.style.transform = 'translate(' + (r.left - box.left) + 'px,' + (r.top - box.top) + 'px)';
    ghost.style.width = r.width + 'px';
    ghost.style.height = r.height + 'px';
    ghost.classList.add('on');
    if (instant || !ghostSeen) {
      void ghost.offsetWidth;
      ghostSeen = true;
    }
    ghost.classList.remove('instant');
  }

  /** 指针高亮统一入口：macOS 的 cursor 事件和 Windows 的 DOM hover 都走这里。 */
  function setHot(node) {
    const tile = node && node.closest ? node.closest('.tile') : null;
    const grab = node && node.closest ? node.closest('.grab') : null;
    const hot = tile || grab;
    if (hotEl && hotEl !== hot) hotEl.classList.remove('hot');
    if (hot) hot.classList.add('hot');
    hotEl = hot;
    const target = tile && !tile.classList.contains('on') && !edit && !gd && !drag ? tile : null;
    if (!target) {
      hideGhost();
      ghostTarget = null;
      return;
    }
    if (ghostTarget === target && ghost.classList.contains('on')) return;
    ghostTarget = target;
    placeGhost(target);
  }

  /** 重画后指针仍停在条上：按最后的位置补一次高亮，Windows 的 DOM hover 不会因重画自愈。 */
  function resyncHot() {
    if (!lastPointer || edit || gd || drag || state.collapsed) return;
    const node = document.elementFromPoint(lastPointer.x, lastPointer.y);
    setHot(node && node.closest('.tile, .grab'));
  }

  /**
   * 按钮的排列：按列纵向、从右向左填充。
   * 先排最右列（贴屏幕边的那一列）从上到下，排满后再向左一列继续从上到下。
   * 网格默认是「一行一行、从左往右」铺，单列看不出差别，多列时顺序就会错乱。
   *
   * 一列能放几个只能量：条铺满屏幕高度，每格高度随档位变，CSS 算不出「除得尽几行」。
   * 超出一列放得下的部分继续往下排（同一套顺序的下一页），滚动照旧，不会横向溢出。
   */
  let agents = null;
  let hoverSource = null;
  let appStatus = null;
  let appStatusFailed = false;
  let closeTimer, suppressHover = null;
  let overCard = false;
  let activating = false;

  function visibleSources() {
    // 状态读不到时退回显示目录里的全部 Agent，避免侧栏空了连会话面板都打不开。
    if (appStatusFailed) return agentCatalog().map(a => a.id);
    const showInstalled = state?.config?.show_installed_agents === true;
    const status = appStatus || [];
    return agentCatalog()
      .filter(a => status.some(s => s.id === a.id && (s.running || (showInstalled && s.installed))))
      .map(a => a.id);
  }

  /** 没有任何正在运行的 Agent 时，Agent 段和待办入口一起隐藏。 */
  function runningAgents() {
    return (appStatus || []).some(s => s.running);
  }

  function dismiss() {
    clearTimeout(closeTimer);
    hoverSource = null;
    overCard = false;
    invoke('close_agents').catch(console.error);
  }

  function leaveSource(button) {
    if (button && suppressHover === button) suppressHover = null;
    if (button && button !== hoverSource) return;
    hoverSource = null;
    clearTimeout(closeTimer);
    if (!overCard) closeTimer = setTimeout(dismiss, 230);
  }

  function previewSource(button) {
    if (!button.isConnected || gd || edit || menuOpen || hoverSource === button) return;
    clearTimeout(closeTimer);
    hoverSource = button;
    hideTip();
    // 会话小窗是悬停 Agent 图标打开的，浅色高亮块让位给卡片的选中态。
    hideGhost();
    ghostTarget = null;
    invoke('show_agent_card', { source: button.dataset.source, offset: button.getBoundingClientRect().top - strip.getBoundingClientRect().top })
      .catch(err => {
        if (hoverSource === button) hoverSource = null;
        toast(String(err), false);
      });
  }

  function enterSource(button) {
    if (state.settings_edit != null || state.more_open || state.config.mode === 'touch' ||
        suppressHover === button) return;
    previewSource(button);
  }

  /** 单击 agent 图标：切换 Agent 本体窗口的显示 / 隐藏；悬停只负责我们自己的会话小窗。 */
  async function activateSource(button) {
    if (activating || edit || gd) return;
    activating = true;
    const source = button.dataset.source;
    try {
      const shown = await invoke('toggle_agent', { source });
      if (shown === null || shown === undefined) {
        // 没有独立窗口（例如只安装了、还没启动）：保留会话预览，别让点击变成没反应。
        if (!hoverSource || hoverSource === button) previewSource(button);
        return;
      }
      suppressHover = button;
      dismiss();
    } catch (err) {
      toast(String(err), false);
    } finally {
      activating = false;
    }
  }

  function updateSources() {
    for (const button of grid.querySelectorAll('[data-source]')) {
      const source = button.dataset.source;
      const meta = agentMeta(source);
      const rows = sessionsOf(agents, source);
      const open = (appStatus || []).some(s => s.id === source && s.running);
      const hasState = Object.keys(STATES).find(k => rows.some(row => row.state === k));
      const status = meta.session
        ? (hasState || (open ? 'open' : 'unknown'))
        : (open ? 'open' : 'closed');
      if (button.dataset.status !== status) button.dataset.status = status;
      const badge = button.querySelector('.badge');
      const count = rows.length > 1 ? String(rows.length) : '';
      if (badge.textContent !== count) badge.textContent = count;
      const statusText = STATES[status] || (status === 'open' ? '已打开' : '未打开');
      const label = meta.session
        ? meta.name + ' · ' + rows.length + ' 个会话 · ' + statusText
        : meta.name + ' · ' + statusText;
      if (button.getAttribute('aria-label') !== label) button.setAttribute('aria-label', label);
      button.classList.toggle('on', !!state.agents_open && !state.agents_todo && state.agents_source === source);
    }
    updateTodo();
    if (ghostTarget && ghostTarget.classList.contains('on')) {
      hideGhost();
      ghostTarget = null;
    }
  }

  /** 待办入口的计数与选中态；会话视图变化时与 Agent 图标一起刷新。 */
  function updateTodo() {
    const button = grid.querySelector('.agent-todo');
    if (!button) return;
    const waiting = (agents?.todoSessions || agents?.sessions || []).filter(s => s.state === 'waiting').length;
    const badge = button.querySelector('.badge');
    const count = waiting > 99 ? '99+' : String(waiting || '');
    if (badge.textContent !== count) badge.textContent = count;
    badge.hidden = !waiting;
    const label = waiting ? 'Agent 待办 · ' + waiting + ' 个会话等你确认' : 'Agent 待办';
    if (button.getAttribute('aria-label') !== label) button.setAttribute('aria-label', label);
    if (button.dataset.tip !== label) button.dataset.tip = label;
    button.classList.toggle('on', !!state.agents_open && !!state.agents_todo);
  }

  /** 固定入口：排在 Agent 图标下、可配置按钮上；点开 Agents 面板的待办页。 */
  function addTodoButton() {
    const icon = el('span', { className: 'glyph' });
    icon.innerHTML = svg('agentTodo');
    const button = el('button', { className: 'tile agent-todo', 'data-act': 'agent-todo' }, [
      icon,
      el('span', { className: 'nm', text: 'Agent 待办', 'data-full': 'Agent 待办' }),
      el('span', { className: 'badge' }),
    ]);
    button.addEventListener('click', () => {
      clearTimeout(closeTimer);
      hoverSource = null;
      overCard = false;
      hideTip();
      hideGhost();
      ghostTarget = null;
      invoke('show_agent_todos', {
        offset: button.getBoundingClientRect().top - strip.getBoundingClientRect().top,
      }).catch(err => toast(String(err), false));
    });
    grid.append(el('div', { className: 'source-cell' }, [button]));
    updateTodo();
  }

  let icons = {};
  function sourceMark(source) {
    const fallback = () => el('span', { className: 'app-name', text: agentName(source).split(/\s+/)[0] });
    if (!icons[source]) return fallback();
    const img = el('img', { className: 'mark', src: icons[source], alt: '', draggable: 'false' });
    img.onerror = () => img.replaceWith(fallback());
    return img;
  }

  async function refreshIcons() {
    try {
      const next = await invoke('agent_icons') || {};
      const old = icons;
      icons = next;
      for (const button of grid.querySelectorAll('[data-source]')) {
        const key = button.dataset.source;
        if (next[key] !== old[key]) button.firstElementChild.replaceWith(sourceMark(key));
      }
    } catch (err) { console.warn(err); }
  }

  async function refreshAppStatus(redraw) {
    try {
      const next = await invoke('agent_apps_status');
      if (!Array.isArray(next)) throw new Error('Agent 列表返回格式不对');
      const signature = () => visibleSources().join(',') + '|' + (runningAgents() ? '1' : '0');
      const before = appStatus ? signature() : null;
      appStatus = next;
      appStatusFailed = false;
      const after = signature();
      if (redraw && before !== after) paint();
      else updateSources();
    } catch (err) {
      console.warn(err);
      // 读不到安装/运行状态时不要把侧栏清空：把目录里的 Agent 全显示出来，
      // 至少能点开面板看窗口列表。
      if (!appStatus) {
        appStatus = agentCatalog().map(a => ({
          id: a.id, name: a.name, session: a.session, localSessions: a.localSessions === true,
          installed: true, running: false,
        }));
        appStatusFailed = true;
        if (redraw) paint();
        else updateSources();
      }
    }
  }

  function addSources() {
    for (const source of visibleSources()) {
      const name = agentName(source);
      const b = el('button', { className: 'tile source', 'data-source': source }, [
        sourceMark(source),
        el('span', { className: 'nm', text: name, 'data-full': name }),
        el('span', { className: 'badge' }), el('span', { className: 'signal' }),
      ]);
      b.addEventListener('mouseenter', () => enterSource(b));
      b.addEventListener('mouseleave', () => leaveSource(b));
      // 触摸模式没有 hover：长按打开会话小窗（与其它按钮长按进编辑同一个节奏），
      // 轻点仍切换 Agent 本体窗口。
      let pressTimer = null;
      let pressFired = false;
      b.addEventListener('pointerdown', () => {
        pressFired = false;
        if (state.config.mode !== 'touch' || edit) return;
        hideTip();
        pressTimer = setTimeout(() => {
          pressFired = true;
          previewSource(b);
        }, 550);
      });
      for (const type of ['pointerup', 'pointercancel', 'pointerleave']) {
        b.addEventListener(type, () => clearTimeout(pressTimer));
      }
      b.addEventListener('click', () => {
        if (pressFired) {
          pressFired = false;
          return;
        }
        activateSource(b);
      });
      grid.append(el('div', { className: 'source-cell' }, [b]));
    }
    updateSources();
  }

  let lastLayout;
  /** 只有内容超过可视高度、真的需要滚动时，才露出中间的拖宽小条。 */
  function syncOverflow() {
    const scrolls = grid.scrollHeight > grid.clientHeight + 0.5;
    strip.classList.toggle('scrolls', scrolls);
  }

  function placeCells() {
    const cells = [...grid.children];
    if (!cells.length) return;
    const cols = Math.max(1, gd?.cols ?? state.config.cols);
    grid.style.gridTemplateColumns = 'repeat(' + cols + ', var(--u))';
    strip.style.setProperty('--cols', String(cols));
    const cs = getComputedStyle(grid);
    const inner = grid.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom);
    const rows = Math.max(1, Math.floor(inner / state.unit));
    if (lastLayout?.first === cells[0] && lastLayout.count === cells.length &&
        lastLayout.cols === cols && lastLayout.rows === rows) return;
    lastLayout = { first: cells[0], count: cells.length, cols, rows };
    cells.forEach((cell, i) => {
      const page = Math.floor(i / (rows * cols));
      const k = i % (rows * cols);
      cell.style.gridRow = String(page * rows + (k % rows) + 1);
      cell.style.gridColumn = String(cols - Math.floor(k / rows));
    });
  }

  let fittedHeight = 0;
  /** 按真实内容算条的自然高度：行数 × 格子 + 内边距 + 分隔线 + 底栏。 */
  function contentMetrics() {
    const cells = [...grid.children];
    const cols = Math.max(1, gd?.cols ?? state.config.cols);
    const rows = Math.max(1, Math.ceil(cells.length / cols));
    const unit = state.unit;
    const gridCS = getComputedStyle(grid);
    const gridPad = parseFloat(gridCS.paddingTop) + parseFloat(gridCS.paddingBottom);
    const stripCS = getComputedStyle(strip);
    const stripPad = parseFloat(stripCS.paddingTop) + parseFloat(stripCS.paddingBottom);
    const footH = foot.hidden ? 0 : foot.getBoundingClientRect().height;
    const dividerH = divider.getBoundingClientRect().height;
    const natural = Math.ceil(rows * unit + gridPad + dividerH + footH + stripPad);
    const workH = state.work?.h || natural;
    return { natural, height: Math.min(natural, workH) };
  }

  function fitStrip() {
    const { natural, height } = contentMetrics();
    strip.style.height = height + 'px';
    if (Math.abs(natural - fittedHeight) >= 0.5) {
      fittedHeight = natural;
      invoke('set_strip_fit', { height: natural }).catch(console.error);
    }
  }

  // 只对按钮变动做位置补间。布局仍由 placeCells 按列计算。
  let painted = null;
  function animateCells(before, added) {
    if (!motion()) return;
    for (const cell of grid.querySelectorAll('[data-i]')) {
      const i = Number(cell.dataset.i);
      const old = before.get(i);
      if (old) {
        const r = cell.getBoundingClientRect();
        const x = old.left - r.left, y = old.top - r.top;
        if (x || y) cell.animate([{ transform: 'translate(' + x + 'px,' + y + 'px)' }, { transform: 'none' }],
          { duration: 160, easing: 'ease-out' });
      } else if (added) cell.animate([{ opacity: 0, transform: 'scale(.7)' }, { opacity: 1, transform: 'none' }],
        { duration: 190, easing: 'ease-out' });
    }
  }
  function paint() {
    drag = null;
    const before = new Map();
    const next = state.pinned.map(v => JSON.stringify([v.id, v.arg, v.label]));
    const changed = painted !== null && JSON.stringify(next) !== JSON.stringify(painted);
    const added = changed && next.length > painted.length;
    if (changed && motion()) {
      const remaining = next.slice();
      for (const cell of grid.querySelectorAll('[data-i]')) {
        const i = remaining.indexOf(painted[Number(cell.dataset.i)]);
        if (i < 0) continue;
        remaining[i] = null;
        before.set(i, cell.getBoundingClientRect());
      }
    }
    painted = next;
    hoverEl = null;
    // 重画会换掉按钮：高亮块下一次必须重新量，别从上一次的旧位置滑过来。
    setHot(null);
    ghostSeen = false;
    hideTip();
    applyConfig(state);
    strip.style.setProperty('--u', state.unit + 'px');
    strip.style.setProperty('--cols', String(state.config.cols));
    strip.classList.toggle('edit', edit);

    // 重画会把 grid 清空：先记下滚动位置，否则任何一次保存都会把列表打回顶部
    const keepTop = grid.scrollTop;
    grid.replaceChildren();
    if (!edit && agents) addSources();
    if (!edit && agents && runningAgents()) addTodoButton();
    const hasAgentSection = !edit && !!grid.querySelector('.source-cell');

    state.pinned.forEach((v, i) => {
      const cell = el('div', { className: 'cell', 'data-i': String(i) });
      // 只在 Agent 段与动作按钮之间画一条线，类别之间不再分组画线。
      if (i === 0 && hasAgentSection) cell.classList.add('group-start');
      const tile = setTip(el('button', { 'aria-label': tip(v), className: 'tile' + (v.unsupported ? ' unsupported' : '') }, [
        glyph(v),
        el('span', { className: 'nm', 'data-full': displayName(v), text: displayName(v) }),
      ]), tip(v));
      tile.addEventListener('click', () => {
        if (pressFired) { pressFired = false; return; }
        if (!edit) runItem(v, tile);
      });
      // 触摸：长按进编辑
      tile.addEventListener('pointerdown', () => {
        pressFired = false;
        hideTip();
        if (state.config.mode === 'touch' && !edit) {
          pressTimer = setTimeout(() => { pressFired = true; setEdit(true); }, 550);
        }
      });
      for (const ev of ['pointerup', 'pointerleave', 'pointercancel']) {
        tile.addEventListener(ev, () => clearTimeout(pressTimer));
      }
      const x = el('button', {
        className: 'x', text: '−', 'data-tip': '移出条', 'aria-label': '移除' + displayName(v),
        onclick: (e) => { e.stopPropagation(); saveCfg((c) => unpin(c, i)); },
      });
      cell.append(tile, x);

      // 编辑时按住拖动换顺序（指针事件实现，不用 HTML5 拖放：Tauri 默认会截走拖放）
      cell.addEventListener('pointerdown', (e) => {
        if (!edit || e.button !== 0 || e.target.closest('.x')) return;
        cell.setPointerCapture(e.pointerId);
        const cells = [...grid.querySelectorAll('[data-i]')];
        const slots = cells.map(n => ({ x: n.offsetLeft, y: n.offsetTop }));
        drag = { i, cell, cells, slots, sx: e.clientX, sy: e.clientY, top: grid.scrollTop,
          pointerId: e.pointerId, moved: false, to: i };
      });
      cell.addEventListener('pointermove', e => {
        const d = drag;
        if (!d || d.cell !== cell || d.pointerId !== e.pointerId) return;
        if (!d.moved && Math.hypot(e.clientX - d.sx, e.clientY - d.sy) < 6) return;
        d.moved = true;
        cell.classList.add('dragging');
        const bounds = grid.getBoundingClientRect();
        if (e.clientY < bounds.top + 16) grid.scrollTop -= 10;
        if (e.clientY > bounds.bottom - 16) grid.scrollTop += 10;
        const dx = e.clientX - d.sx, dy = e.clientY - d.sy + grid.scrollTop - d.top;
        cell.style.transform = 'translate(' + dx + 'px,' + dy + 'px)';
        const x = d.slots[i].x + dx, y = d.slots[i].y + dy;
        let best = Infinity, to = i;
        d.slots.forEach((p, j) => {
          const distance = (p.x - x) ** 2 + (p.y - y) ** 2;
          if (distance < best) { best = distance; to = j; }
        });
        if (to === d.to) return;
        d.to = to;
        d.cells.forEach((node, j) => {
          if (j === i) return;
          const dest = j > i && j <= to ? j - 1 : j < i && j >= to ? j + 1 : j;
          const a = d.slots[j], b = d.slots[dest];
          node.style.transform = 'translate(' + (b.x - a.x) + 'px,' + (b.y - a.y) + 'px)';
        });
      });
      const endDrag = async e => {
        const d = drag;
        if (!d || d.cell !== cell || d.pointerId !== e.pointerId) return;
        drag = null;
        cell.classList.remove('dragging');
        if (e.type === 'pointerup' && d.moved && d.to !== i &&
            e.clientX >= 0 && e.clientX < innerWidth && e.clientY >= 0 && e.clientY < innerHeight) {
          await saveCfg(c => { const [b] = c.buttons.splice(i, 1); c.buttons.splice(d.to, 0, b); });
        }
        for (const node of d.cells) node.style.transform = '';
      };
      cell.addEventListener('pointerup', endDrag);
      cell.addEventListener('pointercancel', endDrag);
      cell.addEventListener('lostpointercapture', endDrag);
      grid.appendChild(cell);
    });

    foot.replaceChildren();
    if (edit) {
      const add = el('button', { className: 'tile', 'data-act': 'add', 'aria-label': '往条上添加', style: 'color:var(--accent)' });
      add.innerHTML = svg('plus');
      add.addEventListener('click', () => invoke('open_settings', { edit: true }).catch(console.error));
      setTip(add, '往条上添加');
      const done = el('button', { className: 'tile on', 'aria-label': '完成编辑' });
      done.innerHTML = svg('check');
      done.addEventListener('click', () => setEdit(false));
      setTip(done, '完成编辑');
      foot.append(el('div', { className: 'cell' }, [add]), el('div', { className: 'cell' }, [done]));
    }

    const logo = el('button', {
      className: 'tile logo', 'data-act': 'settings', 'aria-label': '灵魂侧边栏',
      onclick: () => {
        setEdit(false);
        hideTip();
        invoke('open_settings', { edit: false }).catch(err => toast(String(err), false));
      },
    }, [el('img', { src: 'favicon.png', alt: '', draggable: 'false' })]);
    setTip(logo, '灵魂侧边栏');
    if (!state.config.hide_logo) {
      const remove = el('button', { className: 'x', text: '−', 'data-tip': '移除底部图标', 'aria-label': '移除底部图标',
        onclick: () => saveCfg(c => { c.hide_logo = true; }) });
      foot.prepend(el('div', { className: 'cell' }, [logo, edit ? remove : null]));
    }
    foot.hidden = !foot.childElementCount;
    // 高度先收紧到内容并居中，再按实际网格高度排列；超出一屏的部分继续往下滚动。
    fitStrip();
    // 先按列摆好位置，再量键帽：格子宽度由列宽决定，与摆在第几行无关，但一次量对更省事
    placeCells();
    // 键帽截断要在节点进了布局之后量：此刻宽度才是最终的
    fitCaps(strip);
    // 显式写回滚动位置：同一轮任务里清空再填回来，浏览器通常会自己保住 scrollTop，
    // 但中间只要有一次强制布局就会被夹到 0。这行把行为钉死，代价是一次赋值。
    grid.scrollTop = added ? grid.scrollHeight : keepTop;
    syncOverflow();
    if (changed) animateCells(before, added);
    resyncHot();
  }

  let blankPress;
  strip.addEventListener('pointerdown', e => {
    if (e.pointerType === 'touch' && !e.target.closest('button,.grab')) {
      blankPress = setTimeout(() => strip.dispatchEvent(new Event('contextmenu', { cancelable: true })), 550);
    }
  });
  for (const type of ['pointerup', 'pointercancel', 'pointerleave']) {
    strip.addEventListener(type, () => clearTimeout(blankPress));
  }
  strip.addEventListener('contextmenu', async e => {
    clearTimeout(blankPress);
    e.preventDefault();
    if (state.collapsed || menuOpen || gd || drag) return;
    if (e.target.closest('.cell[data-i] .tile, .logo')) {
      if (state.config.mode !== 'touch') setEdit(!edit);
      return;
    }
    if (e.target.closest('button')) return;
    hideTip();
    menuOpen = true;
    scheduleHide();
    try { await invoke('dock_menu'); }
    catch (err) { toast(String(err), false); }
    finally { menuOpen = false; scheduleHide(); }
  });
  await subscribe('edit-strip', () => setEdit(true));
  await subscribe('toggle-auto-hide', async () => {
    if (await saveCfg(c => { c.auto_hide = !c.auto_hide; })) syncDock();
  });
  await subscribe('toggle-installed-agents', async () => {
    await saveCfg(c => { c.show_installed_agents = !c.show_installed_agents; });
  });

  // 点条上的空白处：退出编辑；「更多」开着时顺手收起（条与「更多」都是自己的窗口，
  // 系统层面不算「点在外面」，不然点了毫无反应）。
  strip.addEventListener('pointerdown', e => {
    if (!e.target.closest('[data-source]') && (state.agents_open || hoverSource)) dismiss();
  });
  strip.addEventListener('click', (e) => {
    if (e.target.closest('.tile, .x, .grab, .cell[data-i]')) return;
    // 添加小框里正在输入，点条上空白不收起，免得把刚打的字丢掉（面板内同理）
    if (state.more_open && state.more_mode !== 'add') invoke('close_more').catch(console.error);
    if (edit) setEdit(false);
  });

  // Windows 上条是普通窗口，WebView 会正常派发 hover；直接用 DOM 事件，
  // 提示就跟着鼠标立刻出现。macOS 的 NSPanel 不派发 hover，仍走下面的 cursor 事件。
  if (state.platform !== 'macos') {
    strip.addEventListener('mouseover', e => {
      lastPointer = { x: e.clientX, y: e.clientY };
      if (state.collapsed) return;
      const hot = e.target.closest('.tile, .grab');
      if (hot) setHot(hot);
      if (state.agents_open) return;
      const hit = e.target.closest('.tile[data-tip], .x[data-tip], .grab[data-tip]');
      if (!hit || hit === hoverEl) return;
      hoverEl = hit;
      showTipText(hit.dataset.tip, hit);
    });
    strip.addEventListener('mouseout', e => {
      const nextInside = e.relatedTarget && e.relatedTarget.closest && e.relatedTarget.closest('.strip');
      if (!nextInside) lastPointer = null;
      const hot = e.target.closest('.tile, .grab');
      if (hot) {
        const next = e.relatedTarget?.closest?.('.tile, .grab') || null;
        if (!next) setHot(null);
      }
      const hit = e.target.closest('.tile[data-tip], .x[data-tip], .grab[data-tip]');
      if (!hit) return;
      if (e.relatedTarget && hit.contains(e.relatedTarget)) return;
      if (hoverEl === hit) {
        hoverEl = null;
        hideTip();
      }
    });
    strip.addEventListener('pointermove', e => {
      lastPointer = { x: e.clientX, y: e.clientY };
    });
    strip.addEventListener('mouseleave', () => {
      lastPointer = null;
    });
  }

  /* 拖左边缘改宽度：按列吸附，列数的唯一算法在 Rust（snap_cols） */
  let pumping = null;
  let latest = null;
  async function pump() {
    try {
      while (latest !== null && gd) {
        const w = latest;
        latest = null;
        const [c, snapped] = await invoke('preview_strip', { width: w });
        gd.last = w;
        gd.snapped = snapped;
        if (!gd) break;
        wtag.textContent = c + ' 列';
        if (c !== gd.cols) {
          gd.cols = c;
          fitStrip();
          placeCells();
          syncOverflow();
        }
      }
    } catch (err) {
      gd.failed = String(err);
    } finally {
      pumping = null;
    }
  }
  grab.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    if (gd) return;
    if (state.more_open) invoke('close_more').catch(console.error);
    clearTimeout(hideTimer);
    grab.setPointerCapture(e.pointerId);
    // 用屏幕坐标算位移：拖动时窗口自己也在变，clientX 会跟着漂
    gd = { pointerId: e.pointerId, sx: e.screenX, w: state.strip.w, cols: state.config.cols };
    grab.classList.add('on');
    wtag.textContent = gd.cols + ' 列';
    wtag.classList.add('on');
  });
  grab.addEventListener('pointermove', (e) => {
    if (!gd || gd.ending || gd.pointerId !== e.pointerId) return;
    latest = gd.requested = gd.w + (gd.sx - e.screenX);
    pumping ??= pump();
  });
  const endGrab = async (e) => {
    if (!gd || gd.ending || gd.pointerId !== e.pointerId) return;
    const g = gd;
    g.ending = true;
    if (e.type === 'pointerup') {
      const width = g.w + (g.sx - e.screenX);
      if (width !== (g.requested ?? g.w)) {
        latest = width;
        pumping ??= pump();
      }
    }
    await pumping;
    try {
      if (g.failed) throw g.failed;
      if (e.type !== 'pointerup' || g.last == null || g.cols === state.config.cols) {
        await invoke('cancel_preview');
        return;
      }
      if (document.body.dataset.motion === 'on' && Math.abs(g.snapped - g.last) > 1) {
        const start = performance.now();
        while (performance.now() - start < 140) {
          const now = await new Promise(requestAnimationFrame);
          const t = Math.max(0, 1 - (now - start) / 140);
          await invoke('preview_strip', { width: g.snapped + (g.last - g.snapped) * t ** 3 });
        }
      }
      state = await invoke('set_cols', { cols: g.cols });
    } catch (err) {
      await invoke('cancel_preview').catch(console.error);
      await toast('调整列数失败：' + String(err), false);
    } finally {
      gd = null;
      scheduleHide();
      grab.classList.remove('on');
      wtag.classList.remove('on');
      paint();
    }
  };
  grab.addEventListener('pointerup', endGrab);
  grab.addEventListener('pointercancel', endGrab);
  grab.addEventListener('lostpointercapture', endGrab);
  window.addEventListener('keydown', e => {
    if (e.key !== 'Escape') return;
    if (gd) endGrab({ pointerId: gd.pointerId, type: 'cancel' });
    else if (drag) {
      const { cell, pointerId } = drag;
      drag = null;
      if (cell.hasPointerCapture(pointerId)) cell.releasePointerCapture(pointerId);
      paint();
    }
    else if (edit) setEdit(false);
    else dismiss();
  });

  new ResizeObserver(() => {
    placeCells();
    syncOverflow();
    if (ghostTarget) placeGhost(ghostTarget, true);
  }).observe(grid);
  grid.addEventListener('scroll', () => {
    if (ghostTarget) placeGhost(ghostTarget, true);
  });

  await refreshAppStatus(false);
  paint();
  syncDock();
  function updateState(e) {
    const old = state;
    state = e.payload;
    syncDock();
    if (!state.agents_open && old.agents_open) {
      if (hoverSource && !hoverSource.matches(':hover')) hoverSource = null;
      overCard = false;
    }
    if (JSON.stringify(old.config) !== JSON.stringify(state.config) ||
        old.unit !== state.unit ||
        old.work?.h !== state.work?.h ||
        old.config_gen !== state.config_gen || old.show_names !== state.show_names ||
        JSON.stringify(old.pinned) !== JSON.stringify(state.pinned)) paint();
    else {
      if (old.agents_open !== state.agents_open || old.agents_source !== state.agents_source ||
          old.agents_todo !== state.agents_todo) updateSources();
    }
  }
  onStripSave = updateState;
  const events = await subscribe('state', updateState);
  await subscribe('agent-hover', e => {
    overCard = e.payload;
    if (overCard) clearTimeout(closeTimer);
    else if (!hoverSource) leaveSource();
  });
  const agentEvents = await watchAgents(view => {
    const first = !agents;
    agents = view;
    if (first && agents) paint();
    else updateSources();
  });
  // 点条之外（桌面、其他窗口）：Rust 收掉「更多」，这里退出编辑态
  await subscribe('outside', () => {
    if (hoverSource || state.agents_open) dismiss();
    if (state.settings_edit == null) setEdit(false);
  });
  // 悬停：Rust 的全局鼠标监听推光标位置过来（条是不抢焦点的面板，WebKit 不派发 hover）
  await subscribe('cursor', (e) => {
    const { x, y, inside } = e.payload;
    lastPointer = inside ? { x, y } : null;
    pointer(inside);
    if (state.collapsed) return;
    const node = inside && !gd && !drag ? document.elementFromPoint(x, y) : null;
    // 悬停高亮只能自己算：条是非 key 的 NSPanel，WebKit 不派发 :hover
    setHot(node && node.closest('.tile, .grab'));

    const source = node?.closest('[data-source]');
    if (source !== suppressHover) suppressHover = null;
    if (source) enterSource(source);
    else if (hoverSource) leaveSource();
    const hit = !state.agents_open && node && node.closest('.tile[data-tip], .x[data-tip], .grab[data-tip]');
    if (hit === hoverEl) return;
    hoverEl = hit;
    if (!hit) { hideTip(); return; }
    showTipText(hit.dataset.tip, hit);
  });
  await reportReady('strip', events && agentEvents);
  refreshIcons();
  setInterval(refreshIcons, 60000);
  setInterval(() => refreshAppStatus(true), 15000);
  if (state.platform === 'windows' && events && agentEvents) {
    // 任务栏接管需要条持续报心跳，原生守护进程才知道侧栏还活着。
    // 心跳常驻：默认关闭时每次直接返回，用户在设置里打开后下一轮立即生效。
    let busy = false;
    async function heartbeat() {
      if (busy || state.config.takeover_taskbar !== true) return;
      busy = true;
      try {
        await invoke('agent_windows', { available: !edit && !!grid.querySelector('[data-source]') });
      } catch (err) { console.warn(err); }
      finally { busy = false; }
    }
    heartbeat();
    setInterval(heartbeat, 3000);
  }
}

/* ---------------- 「更多」弹层 / 添加小框 ---------------- */
async function renderMore() {
  state = await invoke('get_state');
  const box = el('div', { className: 'more' });
  root.appendChild(box);
  const draft = { kind: 'hotkey', name: '', arg: '' };

  /**
   * 点面板里的空白处也收起「更多」。
   * 面板本身也是一个窗口，系统只把「点在我们所有窗口之外」才当成外面；
   * 点面板的留白 / 标题 / 项目之间的缝以前什么都不发生。
   * 按钮、输入框、下拉与组合键录入区不算空白；拖滚动条也不算。
   * 添加小框（add 模式）里不做：那里正在输入，误点空白把输入丢了更糟。
   */
  box.addEventListener('click', (e) => {
    if (state.more_mode === 'add') return;
    const t = e.target;
    if (t.closest('.mi, button, input, select, textarea, .rec')) return;
    if (t.scrollHeight > t.clientHeight && e.offsetX > t.clientWidth) return;
    invoke('close_more').catch(console.error);
  });

  /** 挑动作：点一下就执行；右键或长按固定到条上。 */
  function paintMore() {
    const hd = el('div', { className: 'hd' }, [
      el('span', { text: '更多' }),
      el('button', { text: '设置', onclick: () => invoke('open_settings').catch(console.error) }),
    ]);
    const g = el('div', { className: 'mg' });
    for (const v of state.more) {
      const b = el('button', { className: 'mi' + (v.unsupported ? ' unsupported' : ''), title: tip(v) }, [
        glyph(v),
        el('span', { className: 't', text: displayName(v) }),
      ]);
      let timer = null;
      let fired = false;
      b.addEventListener('click', () => {
        if (fired) { fired = false; return; }
        runItem(v, b);
      });
      // 右键或长按：固定到条上
      b.addEventListener('contextmenu', (e) => { e.preventDefault(); saveCfg((c) => pin(c, v)); });
      b.addEventListener('pointerdown', () => {
        fired = false;
        timer = setTimeout(() => { fired = true; saveCfg((c) => pin(c, v)); }, 600);
      });
      for (const ev of ['pointerup', 'pointerleave', 'pointercancel']) b.addEventListener(ev, () => clearTimeout(timer));
      g.appendChild(b);
    }
    if (!state.more.length) g.appendChild(el('div', { className: 'empty', text: '所有动作都在条上了' }));
    box.append(hd, g, el('div', { className: 'hint', text: '右键或长按：固定到条上' }));
  }

  /** 添加小框：编辑态里点「+」直接在这里挑内置动作、或新建自定义项，不用绕到设置页。 */
  const addHead = el('div', { className: 'hd' });
  const addGrid = el('div', { className: 'mg' });
  const addHint = el('div', { className: 'hint', text: '点上面任意一项就加到条上；下面可以新建自定义项。' });
  const newbox = el('div', { className: 'newbox' });
  let newboxKind = null;
  const addBtn = el('button', {
    className: 'plain pri', text: '新建并加到条上',
    onclick: async () => {
      const arg = draft.arg.trim();
      if (!arg) {
        await toast(draft.kind === 'hotkey' ? '先录入组合键' : '先填内容', false);
        return;
      }
      const b = { id: draft.kind, arg };
      if (draft.name.trim()) b.label = draft.name.trim();
      draft.name = ''; draft.arg = '';
      newboxKind = null; // 下一次 paint 重建录入区，把输入框清空
      await saveCfg((c) => { c.buttons.push(b); });
      paint();
    },
  });

  function paintAdd() {
    // 上半（挑动作）每次状态变化都重建；下半的新建区保持同一个节点，
    // 否则每次保存 / 条外点击都会把输入框重建一遍，正在打的字和焦点全丢。
    addHead.replaceChildren(
      el('span', { text: '添加到条上' }),
      el('button', { text: '关闭', onclick: () => invoke('close_more').catch(console.error) }),
    );
    addGrid.replaceChildren();
    for (const v of state.more) {
      const b = el('button', { className: 'mi add' + (v.unsupported ? ' unsupported' : ''), title: '加到条上：' + tip(v) }, [
        glyph(v),
        el('span', { className: 't', text: displayName(v) }),
        el('span', { className: 'pin', text: '+' }),
      ]);
      b.addEventListener('click', () => saveCfg((c) => pin(c, v)));
      addGrid.appendChild(b);
    }
    if (!state.more.length) addGrid.appendChild(el('div', { className: 'empty', text: '内置动作都已在条上' }));
    if (newboxKind !== draft.kind) {
      newboxKind = draft.kind;
      newbox.replaceChildren(...customFields(draft, paint), el('div', { className: 'row' }, [addBtn]));
    }
    if (!box.contains(newbox)) box.replaceChildren(addHead, addGrid, addHint, newbox);
  }

  function paint() {
    applyConfig(state);
    if (state.more_mode === 'add') {
      box.classList.add('add');
      paintAdd();
    } else {
      box.classList.remove('add');
      box.replaceChildren();
      paintMore();
    }
  }

  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') invoke('close_more').catch(console.error);
  });
  paint();
  const events = await subscribe('state', (e) => { state = e.payload; paint(); });
  await subscribe('outside', () => invoke('close_more').catch(console.error));
  await reportReady('more', events);
}

/* ---------------- Agents 面板 ---------------- */
async function renderAgents() {
  let view, timer, previous, lastContent, enterTimer, shown = 20;
  const PAGE = 20;
  const wrap = el('div', { className: 'agents' });
  root.append(wrap);
  const close = () => invoke('close_agents').catch(console.error);
  const hovering = inside => invoke('agent_hover', { inside }).catch(console.error);
  wrap.addEventListener('mouseenter', () => hovering(true));
  wrap.addEventListener('mouseleave', () => hovering(false));
  window.addEventListener('keydown', e => { if (e.key === 'Escape') close(); });

  let desktop = [], reading = false;
  async function refreshWindows() {
    if (reading || !state?.agents_open) return;
    reading = true;
    try {
      desktop = await invoke('agent_windows', { available: false }) || [];
      paint();
    } catch (err) { console.warn(err); }
    finally { reading = false; }
  }

  function ago(ms) {
    if (!ms) return '';
    const sec = Math.max(0, Math.floor((Date.now() - ms) / 1000));
    if (sec < 60) return sec + ' 秒前';
    if (sec < 3600) return Math.floor(sec / 60) + ' 分前';
    if (sec < 86400) return Math.floor(sec / 3600) + ' 时前';
    return Math.floor(sec / 86400) + ' 天前';
  }

  // 只在下一个显示值发生变化时唤醒。卡片重绘或关闭时丢弃旧节点。
  function scheduleAges(list) {
    clearTimeout(timer);
    const ages = [...list.querySelectorAll('[data-at]')];
    if (!ages.length) return;
    function tick() {
      const now = Date.now();
      let delay = 86400000;
      for (const node of ages) {
        const at = Number(node.dataset.at);
        if (!Number.isFinite(at)) continue;
        const elapsed = Math.max(0, now - at);
        const unit = elapsed < 60000 ? 1000 : elapsed < 3600000 ? 60000
          : elapsed < 86400000 ? 3600000 : 86400000;
        delay = Math.min(delay, unit - elapsed % unit);
        const label = ago(at);
        if (node.textContent !== label) node.textContent = label;
      }
      timer = setTimeout(tick, delay + 20);
    }
    tick();
  }

  // 后端只给 cwd，项目名取最后一段目录；取不到就归到「未标注项目」
  function groupOf(s) {
    const parts = String(s.cwd || '').split(/[\\/]/).filter(Boolean);
    return parts.length ? parts[parts.length - 1] : '未标注项目';
  }

  function sessionRow(s, index) {
    const st = STATES[s.state] || STATES.unknown;
    const dot = el('span', { className: 'dot ' + s.state, title: st });
    const name = el('span', { className: 'session-title', text: s.title || s.id });
    const meta = el('div', { className: 'meta' });
    if (s.agent) meta.appendChild(el('span', { text: s.agent }));
    meta.appendChild(el('span', { className: 'grp', text: groupOf(s) }));
    const at = ago(s.updatedAt);
    if (at) meta.appendChild(el('span', { text: at, 'data-at': s.updatedAt }));
    // 状态不能只靠颜色：色弱与截图里都要能读出来
    meta.appendChild(el('span', { className: 'stx ' + s.state, text: st }));
    const row = el('div', {
      className: 'agent ' + s.state, title: s.cwd || '',
    }, [
      el('div', { className: 'line' }, [dot, name]),
      s.detail ? el('div', { className: 'detail', text: s.detail }) : null,
      meta,
    ]);
    // 行错开出现只在前几行；超过八行就不再继续加延迟，免得最后一行等太久。
    row.style.setProperty('--i', String(Math.min(index, 8)));
    return row;
  }

  function paint() {
    if (!state?.agents_open) {
      clearTimeout(timer);
      clearTimeout(enterTimer);
      timer = null;
      previous = null;
      lastContent = null;
      shown = PAGE;
      wrap.classList.remove('enter');
      return;
    }
    applyConfig(state);
    const todo = state.agents_todo === true;
    const source = state.agents_source;
    const meta = todo ? { id: 'todo', name: 'Agent 待办', session: true } : agentMeta(source);
    const rows = todo ? (view?.todoSessions || view?.sessions || []).filter(s => s.state === 'waiting') : sessionsOf(view, source);
    const local = meta.localSessions === true;
    const store = view?.storeAvailable?.[source];
    const windows = todo ? [] : desktop
      .filter(([key]) => key === source)
      .map(([, w]) => w)
      .sort((a, b) => (a.title || '').localeCompare(b.title || '') || a.id.localeCompare(b.id));
    const hook = todo ? undefined : view?.installed?.find(h => h.source === source);
    const mode = todo ? 'todo' : 'source:' + source;
    if (previous !== mode) shown = PAGE;
    // 焦点变化（focused 字段）不参与内容比较：否则每次切窗口都整块重绘列表。
    const content = JSON.stringify([
      todo,
      rows.map(r => [r.id, r.state, r.title, r.cwd, r.detail, r.updatedAt, r.agent]),
      windows.map(w => [w.id, w.title, w.minimized, w.pid]),
      hook, view?.disabled, view?.error, view?.storeAvailable, !!view, meta,
    ]);
    if (previous === mode && lastContent === content) return;
    const opening = previous === null;
    lastContent = content;
    const top = previous === mode ? wrap.querySelector('.list')?.scrollTop || 0 : 0;
    previous = mode;
    const head = el('div', { className: 'head' }, [
      el('h1', { text: todo ? 'Agent 待办' : meta.name }),
      el('span', { className: 'count', text: String(rows.length) }),
      todo
        ? el('button', { className: 'icon', text: '✕', title: '收起 (Esc)', onclick: close })
        : el('button', {
            className: 'icon', text: '设置', title: '打开设置',
            onclick: async () => {
              await close();
              await invoke('open_settings').catch(err => toast(String(err), false));
            },
          }),
    ]);
    const list = el('div', { className: 'list' });
    let rowIndex = 0;
    for (const w of windows) {
      const row = el('button', { className: 'desktop-window', title: w.title,
        onclick: async () => {
          try {
            if (!await invoke('activate_agent', { source, id: w.id, pid: w.pid })) {
              throw new Error('窗口已关闭或已变化，请重新选择');
            }
            await close();
          } catch (err) { toast(String(err), false); refreshWindows(); }
        },
      }, [el('span', { text: w.title }), el('small', { text: w.minimized ? '恢复窗口' : '切换窗口' })]);
      row.style.setProperty('--i', String(Math.min(rowIndex++, 8)));
      list.append(row);
    }
    let note = todo ? undefined : hook?.problem;
    if (!todo && meta.session && !local && view?.disabled) note = '会话采集已关闭，可在设置里重新接入。';
    if (!rows.length && !note) {
      note = !view ? '读取中…' : view.error || (todo
        ? '目前没有需要你处理的会话。'
        : meta.session
          ? (local
            ? (store === false ? '未检测到 ' + meta.name + ' 的本地会话库。' : '暂无会话')
            : !hook?.events?.length
              ? '尚未接入，请在设置里安装 hook，再重新打开会话。' : '暂无会话')
          : windows.length ? '仅显示独立窗口，不采集会话状态。' : '未检测到该 Agent 的窗口。');
    }
    if (note) list.append(el('div', { className: 'empty', text: note }));
    // 会话顺序完全跟来源自己的顺序走，不再按状态把「等你」抽到最上面。
    // 只先渲染一页，点「加载更多」再加载下一批，避免一次把 50 条都挂进 DOM。
    const page = rows.slice(0, shown);
    for (const row of page) list.append(sessionRow(row, rowIndex++));
    const loadMore = () => {
      if (shown >= rows.length) return;
      shown = Math.min(rows.length, shown + PAGE);
      lastContent = null;
      paint();
    };
    if (rows.length > shown) {
      list.append(el('button', {
        className: 'load-more', type: 'button',
        text: '加载更多（已显示 ' + shown + ' / ' + rows.length + '）',
        onclick: loadMore,
      }));
    }
    if ((todo || meta.session) && rows.length && !windows.length) {
      list.append(el('div', { className: 'readonly-note',
        text: '仅显示会话状态，无法定位具体的终端标签页。' }));
    }
    wrap.replaceChildren(head, list);
    list.scrollTop = top;
    scheduleAges(list);
    if (opening) {
      clearTimeout(enterTimer);
      wrap.classList.remove('enter');
      void wrap.offsetWidth;
      wrap.classList.add('enter');
      // 面板 260ms + 行的 18ms 错开，结束后摘掉类名，后续重绘不再重播。
      enterTimer = setTimeout(() => wrap.classList.remove('enter'), 760);
    }
  }
  const events = await subscribe('state', e => {
    const wasOpen = state?.agents_open;
    state = e.payload;
    paint();
    if (!wasOpen) refreshWindows();
  });
  const initial = await invoke('get_state');
  state ??= initial;
  const agentEvents = await watchAgents(next => { view = next; paint(); });
  await reportReady('agents', events && agentEvents);
  refreshWindows();
  setInterval(refreshWindows, 3000);
}

async function renderToast() {
  const box = el('div', { className: 'toast' });
  root.appendChild(box);

  function show(payload) {
    box.className = 'toast ' + (payload.ok ? 'ok' : 'bad');
    box.textContent = payload.message;
  }

  // 窗口是懒创建的：先拉一次最近一条提示，再挂监听，第一条才不会丢
  try {
    const pending = await invoke('get_toast');
    if (pending) show(pending);
  } catch (err) {
    console.error(err);
  }
  const events = await subscribe('toast', (e) => show(e.payload));
  await reportReady('toast', events);
}

/* ---------------- 悬停提示窗口 ---------------- */
async function renderTip() {
  const box = el('div', { className: 'tipbox' });
  root.appendChild(box);
  let shown = false;
  let hideTimer = null;

  /** 第一次出现淡入；窗口一直开着时换内容只原地换字，不重新弹一次。 */
  function show(text) {
    clearTimeout(hideTimer);
    hideTimer = null;
    box.textContent = text;
    box.classList.remove('leaving');
    if (!shown) {
      shown = true;
      if (animationsOn()) {
        box.classList.remove('enter');
        void box.offsetWidth;
        box.classList.add('enter');
      }
    } else {
      box.classList.remove('enter');
    }
  }
  /** Rust 收到 hide_tip 后会先发 tip-hide，再等淡出结束才真正隐藏窗口。 */
  function leave() {
    clearTimeout(hideTimer);
    box.classList.remove('enter');
    if (animationsOn()) {
      box.classList.add('leaving');
      hideTimer = setTimeout(() => {
        shown = false;
        box.classList.remove('leaving');
        box.textContent = '';
      }, 140);
    } else {
      shown = false;
      box.classList.remove('leaving');
      box.textContent = '';
    }
  }
  box.addEventListener('animationend', () => box.classList.remove('enter'));

  // 窗口是懒创建的：先拉一次最近一条，再挂监听，第一条才不会丢
  try {
    const pending = await invoke('get_tip');
    if (pending) box.textContent = pending;
  } catch (err) {
    console.error(err);
  }
  try {
    const initial = await invoke('get_state');
    if (initial) {
      state = initial;
      applyConfig(state);
    }
  } catch (err) {
    console.error(err);
  }
  const events = await subscribe('tip', (e) => show(e.payload));
  await subscribe('tip-hide', leave);
  await subscribe('state', (e) => {
    if (!e.payload) return;
    state = e.payload;
    applyConfig(state);
  });
  await reportReady('tip', events);
}

/* ---------------- 设置 ---------------- */
const CODE_KEY = {
  Escape: 'Esc', Enter: 'Enter', NumpadEnter: 'Enter', Tab: 'Tab', Backspace: 'Backspace', Delete: 'Delete',
  Space: 'Space', Home: 'Home', End: 'End', PageUp: 'PgUp', PageDown: 'PgDn',
  ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right',
  Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Semicolon: ';', Quote: "'",
  Comma: ',', Period: '.', Slash: '/', Backslash: '\\', Backquote: '`',
};

/** 按物理键位取主键名：Alt 在 macOS 上会改变 e.key，用 e.code 才稳。认不出返回 null。 */
function keyOf(e) {
  if (CODE_KEY[e.code]) return CODE_KEY[e.code];
  let m = /^Key([A-Z])$/.exec(e.code);
  if (m) return m[1];
  m = /^Digit(\d)$/.exec(e.code);
  if (m) return m[1];
  m = /^F(\d{1,2})$/.exec(e.code);
  if (m) return 'F' + m[1];
  return null;
}

const KINDS = [
  ['hotkey', '快捷键'], ['runScript', '脚本'], ['runApp', '固定 App'], ['openUrl', '网址'], ['typeText', '输入文字'],
];
/** 按键大小档位。值与 Rust 的 core::Size 一一对应，改一边就要改另一边。 */
const SIZES = [['sm', '小'], ['md', '标准'], ['lg', '大'], ['xl', '特大']];
const KIND_HINT = {
  runScript: ['脚本路径（绝对路径，或 ~/ 开头）', '~/bin/clean.sh'],
  runApp: ['App 名称或路径', 'Safari'],
  openUrl: ['网址', 'https://example.com'],
  typeText: ['要输入的文字', ''],
};

async function renderSettings() {
  state = await invoke('get_state');
  let cfg = structuredClone(state.config);
  // cfg 是从哪一版配置克隆的：保存时带回去，对不上就说明手里的是旧配置
  let cfgGen = state.config_gen;
  let dirty = false;
  let note = null;
  // 接入状态与 Agent 清单不在每次状态广播里重拉
  let hooks = null;
  let agentApps = null;
  let loadingApps = false;
  let confirmClean = false;
  let tab = 'general';
  let saving = false;
  let retryRequired = false;
  let category = '';
  let query = '';
  let renderedTab = null;
  let enterTimer = null;
  const scrollTops = { general: 0, buttons: 0, agents: 0 };
  const draft = { kind: 'hotkey', name: '', arg: '', toStrip: true };

  const wrap = el('div', { className: 'settings' });
  root.appendChild(wrap);
  const noteNode = el('div', { className: 'msg', hidden: true });
  const body = el('div', { className: 'settings-body' });
  const head = el('div', { className: 'settings-head' });
  const footStatus = el('span', { className: 'foot-status' });
  const saveBtn = el('button', { className: 'plain pri', text: '保存', onclick: () => save() });
  const resetBtn = el('button', { className: 'plain', text: '恢复默认', onclick: reset });
  const closePanel = () => invoke('close_settings').catch(console.error);
  const closeBtn = el('button', {
    className: 'close-settings', 'aria-label': '关闭', text: '×', onclick: closePanel,
  });
  const tabs = el('nav', { className: 'settings-tabs', 'aria-label': '设置分类' });
  const tabPill = el('span', { className: 'settings-tab-pill', 'aria-hidden': 'true' });
  tabs.append(tabPill);
  for (const [key, title] of [['general', '通用'], ['buttons', '按钮'], ['agents', 'Agent']]) {
    tabs.append(el('button', {
      text: title, 'data-tab': key, 'aria-pressed': String(key === tab),
      onclick: () => {
        if (tab === key) return;
        scrollTops[tab] = body.scrollTop;
        tab = key;
        render(true);
        tabs.querySelector('[data-tab="' + key + '"]')?.focus({ preventScroll: true });
      },
    }));
  }
  const placeTabPill = (instant = false) => {
    const active = tabs.querySelector('button[aria-pressed="true"]');
    if (!active || !active.offsetWidth) return;
    if (instant) tabPill.classList.add('instant');
    tabPill.style.width = active.offsetWidth + 'px';
    tabPill.style.height = active.offsetHeight + 'px';
    tabPill.style.transform = 'translate(' + active.offsetLeft + 'px,' + active.offsetTop + 'px)';
    if (instant) {
      void tabPill.offsetWidth;
      tabPill.classList.remove('instant');
    }
  };
  head.append(
    el('div', { className: 'title-row' }, [el('h1', { text: '灵魂侧边栏' }), closeBtn]),
    tabs,
  );
  const footer = el('div', { className: 'settings-foot' }, [
    footStatus,
    el('div', { className: 'settings-actions' }, [resetBtn, saveBtn]),
  ]);
  wrap.append(head, body, footer);

  const updateActions = () => {
    saveBtn.disabled = !dirty || saving;
    resetBtn.hidden = tab !== 'general';
    footStatus.textContent = saving ? '正在保存…' : dirty ? '有未保存的更改' : '';
  };
  const markDirty = () => {
    dirty = true;
    updateActions();
  };
  const paintNote = () => {
    if (!note) {
      noteNode.hidden = true;
      noteNode.textContent = '';
      noteNode.className = 'msg';
      return;
    }
    noteNode.hidden = false;
    noteNode.className = 'msg ' + note.kind;
    noteNode.textContent = note.text;
  };
  const nameOf = (b) => {
    const base = (state.actions.find((a) => a.id === b.id) || {}).label || b.id;
    return displayName({ id: b.id, arg: b.arg, label: b.label || base });
  };
  const field = (name, control) => el('div', { className: 'field' }, [
    el('span', { className: 'field-name', text: name }), control,
  ]);

  async function save(quick = false) {
    if (saving) return false;
    saving = true;
    wrap.inert = true;
    updateActions();
    const staged = quick && dirty;
    const payload = staged ? { ...cfg, buttons: state.config.buttons, extras: state.config.extras } : cfg;
    let ok = false;
    try {
      state = await invoke('save_config', { cfg: payload, baseGen: cfgGen });
      if (!staged) cfg = structuredClone(state.config);
      cfgGen = state.config_gen;
      dirty = staged;
      retryRequired = false;
      if (!quick) note = { kind: 'ok', text: '已保存。' };
      else if (!staged) note = null;
      ok = true;
    } catch (err) {
      // 冲突（配置在外部被改过）：保留用户正在编辑的内容，只把版本号对齐；
      // 再点一次保存才会以自己的版本覆盖。校验失败则什么都不动。
      let conflict = false;
      try {
        state = await invoke('get_state');
        conflict = state.config_gen !== cfgGen;
        if (conflict) cfgGen = state.config_gen;
      } catch (e) {
        console.error(e);
      }
      dirty = retryRequired = true;
      note = conflict
        ? { kind: 'warn', text: '配置在外部被修改过，已重新载入。你的修改还在，再点一次保存会用你的版本覆盖。' }
        : { kind: 'bad', text: '保存失败：' + String(err) };
      ok = false;
    }
    saving = false;
    wrap.inert = false;
    paintNote();
    updateActions();
    if (!ok) noteNode.scrollIntoView({ block: 'nearest' });
    else if (!quick) render();
    return ok;
  }

  async function reset() {
    try {
      state = await invoke('reset_config');
      cfg = structuredClone(state.config);
      cfgGen = state.config_gen;
      dirty = retryRequired = false;
      note = { kind: 'ok', text: '已恢复默认，旧配置已备份。' };
    } catch (err) {
      note = { kind: 'bad', text: '恢复失败：' + String(err) };
    }
    render();
  }

  function statusCard() {
    const rows = [
      el('div', { className: 'field' }, [el('span', { className: 'field-name', text: '平台' }), el('span', { text: state.platform })]),
      el('div', { className: 'field' }, [el('span', { className: 'field-name', text: '配置文件' }), el('small', { text: state.config_path })]),
    ];
    if (!state.permission.granted) {
      rows.push(el('div', { className: 'msg warn', text: state.permission.hint || '缺少系统权限，动作会明确报错而不是假装成功。' }));
      rows.push(el('div', { className: 'row' }, [el('button', {
        className: 'plain pri', text: '打开辅助功能设置',
        onclick: () => invoke('open_permission_settings').catch((e) => { note = { kind: 'bad', text: String(e) }; paintNote(); }),
      })]));
    }
    for (const t of state.issues) rows.push(el('div', { className: 'msg warn', text: t }));
    rows.push(el('div', { className: 'row' }, [el('button', {
      className: 'plain', text: '退出 SoulFloat', onclick: () => invoke('quit'),
    })]));
    return el('div', { className: 'card status' }, [el('h2', { text: '状态与权限' }), ...rows]);
  }

  function appearanceCard() {
    const controls = {};
    const sync = () => {
      for (const fn of Object.values(controls)) fn();
    };
    const choice = (name, key, options, value = cfg[key]) => {
      const current = key === 'show_names'
        ? () => cfg.show_names ?? (cfg.mode === 'touch')
        : () => cfg[key];
      const node = seg(options, value, (v) => {
        if (saving || String(v) === String(current())) return;
        cfg[key] = v;
        applyConfig({ config: cfg, show_names: cfg.show_names ?? (cfg.mode === 'touch') });
        sync();
        if (retryRequired) render();
        else save(true);
      });
      controls[key] = () => node.setValue(current());
      return field(name, node);
    };
    const autoSwitch = el('button', {
      className: 'auto-switch', role: 'switch', 'aria-label': '自动隐藏',
      'aria-checked': String(!!cfg.auto_hide),
      onclick: () => {
        if (saving) return;
        cfg.auto_hide = !cfg.auto_hide;
        autoSwitch.setAttribute('aria-checked', String(!!cfg.auto_hide));
        if (retryRequired) render();
        else save(true);
      },
    });
    controls.auto_hide = () => autoSwitch.setAttribute('aria-checked', String(!!cfg.auto_hide));
    const autoHint = el('p', {
      className: 'sub', text: cfg.mode === 'touch' ? '轻点屏幕右缘展开' : '将指针移到屏幕右缘展开',
    });
    controls.auto_hint = () => {
      autoHint.textContent = cfg.mode === 'touch' ? '轻点屏幕右缘展开' : '将指针移到屏幕右缘展开';
    };
    const look = el('div', { className: 'card appearance' }, [
      el('h2', { text: '外观' }),
      choice('主题', 'theme', [['auto', '跟随系统'], ['light', '浅色'], ['dark', '深色']]),
      choice('显示名称', 'show_names', [[true, '开启'], [false, '关闭']], cfg.show_names ?? (cfg.mode === 'touch')),
      choice('底部图标', 'hide_logo', [[false, '显示'], [true, '隐藏']], !!cfg.hide_logo),
      choice('动效', 'motion', [[true, '开启'], [false, '关闭']]),
    ]);
    const layout = el('div', { className: 'card appearance' }, [
      el('h2', { text: '布局与交互' }),
      choice('操作模式', 'mode', [['pc', '电脑'], ['touch', '触摸']]),
      choice('按键大小', 'size', SIZES),
      choice('排列', 'cols', [1, 2, 3, 4, 5].map(n => [n, n + ' 列'])),
      el('div', { className: 'auto-row' }, [
        el('div', {}, [el('b', { text: '自动隐藏' }), autoHint]),
        autoSwitch,
      ]),
    ]);
    return [look, layout];
  }

  function buttonsCard() {
    const actionOf = id => state.actions.find(a => a.id === id);
    const matches = id => !category || actionOf(id)?.category === category;
    const filters = el('div', { className: 'filters' }, ['', ...state.categories].map(cat =>
      el('button', {
        text: cat || '全部', 'aria-pressed': String(category === cat), onclick: () => {
          if (category === cat) return;
          category = cat;
          render();
        },
      })));
    const search = el('input', { type: 'search', placeholder: '搜索按钮', 'aria-label': '搜索按钮' });
    search.value = query;
    const ul = el('ul', { className: 'items pinned' });
    cfg.buttons.forEach(b => {
      if (!matches(b.id)) return;
      const view = { id: b.id, arg: b.arg, label: nameOf(b) };
      ul.appendChild(el('li', {}, [
        glyph(view), el('span', { className: 'n', text: view.label, title: view.label }),
        el('small', { text: '已添加' }),
      ]));
    });
    const available = el('ul', { className: 'items available' });
    const candidates = state.actions.filter(a => !isCustom(a.id) && !cfg.buttons.some(b => b.id === a.id));
    for (const a of [...candidates, ...cfg.extras]) {
      if (!matches(a.id)) continue;
      const name = nameOf(a);
      available.append(el('li', {}, [
        glyph({ ...a, label: name }), el('span', { className: 'n', text: name, title: name }),
        a.unsupported ? el('small', { text: '不支持' }) : null,
        el('button', {
          text: '＋ 添加', 'aria-label': '添加' + name,
          onclick: () => {
            pin(cfg, a);
            if (dirty || retryRequired) { markDirty(); render(); }
            else save();
          },
        }),
      ]));
    }
    const empty = el('p', { className: 'sub', text: '没有匹配的按钮' });
    function filter() {
      query = search.value;
      let count = 0;
      for (const row of [...ul.children, ...available.children]) {
        row.hidden = !row.querySelector('.n').textContent.toLowerCase().includes(query.trim().toLowerCase());
        if (!row.hidden) count++;
      }
      empty.hidden = count > 0;
    }
    search.addEventListener('input', filter);
    filter();
    return el('div', { className: 'card manage' }, [
      el('div', { className: 'card-head' }, [
        el('h2', { text: '按钮' }),
        el('small', { text: cfg.buttons.length + ' 个已固定' }),
      ]),
      el('p', { className: 'sub', text: '在侧栏中拖动排序，点减号移除。移出的自定义项会回到「可添加」。' }),
      el('div', { className: 'catalog' }, [
        search, filters,
        el('h3', { text: '已固定' }),
        ul,
        el('h3', { text: '可添加' }),
        available,
        empty,
      ]),
    ]);
  }

  function customCard() {
    const [kindSeg, nameIn, body] = customFields(draft, render);
    const addBtn = el('button', {
      className: 'plain pri', text: '添加',
      onclick: () => {
        const arg = draft.arg.trim();
        if (!arg) {
          note = { kind: 'bad', text: draft.kind === 'hotkey' ? '先录入组合键' : '先填内容' };
          paintNote();
          noteNode.scrollIntoView({ block: 'nearest' });
          return;
        }
        const b = { id: draft.kind, arg };
        if (draft.name.trim()) b.label = draft.name.trim();
        if (draft.toStrip) cfg.buttons.push(b); else cfg.extras.push(b);
        draft.name = ''; draft.arg = '';
        note = { kind: 'warn', text: '已加入，点「保存」后生效。' };
        markDirty();
        render();
      },
    });
    const ul = el('ul', { className: 'items' });
    cfg.extras.forEach((b, i) => {
      ul.appendChild(el('li', {}, [
        el('span', { className: 'n', text: nameOf(b) }),
        el('small', { text: '未固定' }),
        el('button', { text: '放到条上', onclick: () => { cfg.buttons.push(cfg.extras.splice(i, 1)[0]); markDirty(); render(); } }),
        el('button', { text: '✕', title: '删除', onclick: () => { cfg.extras.splice(i, 1); markDirty(); render(); } }),
      ]));
    });
    return el('div', { className: 'card custom' }, [
      el('h2', { text: '新建自定义按钮' }),
      kindSeg,
      nameIn,
      body,
      field('放在', seg([['strip', '条上'], ['more', '可添加列表']], draft.toStrip ? 'strip' : 'more', (v) => {
        draft.toStrip = v === 'strip';
      })),
      el('div', { className: 'row' }, [addBtn]),
      el('p', { className: 'sub', text: '脚本与 App 会以你当前账户的权限直接运行，只添加你信任的内容。' }),
      cfg.extras.length ? ul : null,
    ]);
  }

  async function refreshHooks() {
    try {
      hooks = await invoke('agents_hooks_status');
      return true;
    } catch (err) {
      console.error(err);
      return false;
    }
  }

  async function hooksAction(name, okText) {
    // 命令失败也先重拉一次状态：install/uninstall 可能已改了成功的那个来源，
    // 「其余已装」的提示与卡片必须对得上。
    let err = null;
    try {
      await invoke(name);
    } catch (e) {
      err = e;
    }
    const refreshed = await refreshHooks();
    if (err) note = { kind: 'bad', text: '操作失败：' + String(err) };
    else if (!refreshed) note = { kind: 'warn', text: okText + '（接入状态没刷新，重开设置看看）' };
    else note = { kind: 'ok', text: okText };
    render();
  }

  function agentManageCard() {
    const rows = el('div', { className: 'agent-apps' });
    if (!agentApps) {
      rows.append(el('p', { className: 'sub', text: '读取中…' }));
    } else {
      for (const a of agentApps) {
        const status = a.running ? '已打开' : a.installed ? '已安装' : '未安装';
        rows.append(el('div', { className: 'agent-app-row' }, [
          el('span', { className: 'n', text: a.name }),
          el('small', { className: 'kind', text: a.session ? (a.localSessions ? '会话读取' : '会话接入') : '独立窗口' }),
          el('small', { className: 'st' + (a.running ? ' on' : ''), text: status }),
        ]));
      }
    }
    return el('div', { className: 'card manage-apps' }, [
      el('div', { className: 'card-head' }, [
        el('h2', { text: 'Agent 管理' }),
        el('button', {
          className: 'plain mini', text: '刷新',
          onclick: () => { agentApps = null; render(); },
        }),
      ]),
      el('p', { className: 'sub', text: '支持常见 Agent 的独立窗口与会话来源。侧栏默认只显示正在运行的 Agent；右键侧栏空白处勾选「显示已安装的 Agent」后，已安装但没启动的也会列出来。' }),
      state.platform === 'windows' ? el('div', { className: 'auto-row takeover' }, [
        el('div', {}, [
          el('b', { text: '接管任务栏' }),
          el('p', { className: 'sub', text: '隐藏这些独立 Agent 窗口的任务栏按钮；打开后它们也会从 Alt+Tab 消失，只能从侧栏切换。关闭此项或退出侧栏即恢复；进入编辑或侧栏没有 Agent 图标时暂停接管。共享终端和浏览器不受影响。' }),
        ]),
        el('button', {
          className: 'auto-switch', role: 'switch', 'aria-label': '接管任务栏',
          'aria-checked': String(cfg.takeover_taskbar === true),
          onclick: () => {
            cfg.takeover_taskbar = cfg.takeover_taskbar !== true;
            if (retryRequired) render(); else save(true);
          },
        }),
      ]) : null,
      rows,
    ]);
  }

  function agentsCard() {
    const label = (s) => (s === 'claude' ? 'Claude Code' : s === 'codex' ? 'Codex' : s);
    const rows = [];
    if (!hooks) {
      rows.push(el('p', { className: 'sub', text: '接入状态读取中…' }));
    } else {
      for (const it of hooks.installed) {
        const st = it.problem
          ? '配置有问题：' + it.problem
          : it.events.length
            ? '已接入（' + it.events.length + ' 个事件）'
            : it.exists ? '未接入' : '未接入（需要时会新建配置）';
        rows.push(el('details', { className: 'connection' }, [
          el('summary', {}, [el('span', { text: label(it.source) }), el('small', { text: st })]),
          el('p', { className: 'sub', text: it.configPath }),
        ]));
      }
      if (hooks.disabled) {
        rows.push(el('div', { className: 'msg warn', text: '你彻底清理过：App 启动时不会自动接入。点「安装 / 修复」可以重新接上。' }));
      } else if (hooks.off) {
        rows.push(el('div', { className: 'msg warn', text: '你移除过 hook：App 启动时不会自动补装，已采集的会话数据还在。' }));
      } else {
        rows.push(el('p', { className: 'sub', text: '启动时自动接入已安装的 Claude Code 和 Codex。其他工具的 hook 保持不变。' }));
      }
      rows.push(el('p', { className: 'sub', text: '会话数据目录：' + hooks.stateDir }));
    }
    const install = el('button', { className: 'plain pri', text: '安装 / 修复', onclick: () => hooksAction('install_agents', '已接入；重启已打开的 Claude Code / Codex 会话后开始上报。') });
    const remove = el('button', { className: 'plain', text: '移除 hook', onclick: () => hooksAction('remove_agents_hooks', '已移除 hook，App 不会再自动补装；已采集的会话数据保留。') });
    const clean = el('button', {
      className: 'plain',
      text: confirmClean ? '再点一次确认清理' : '彻底清理…',
      onclick: async () => {
        if (!confirmClean) {
          confirmClean = true;
          note = { kind: 'warn', text: '彻底清理会撤掉两个来源的 hook、删掉备份、安装记录与已采集的会话数据，之后 App 也不会自动接入。再点一次确认。' };
          render();
          return;
        }
        confirmClean = false;
        await hooksAction('clean_agents', '已彻底清理；App 不会再自动接入，点「安装 / 修复」可以重新接上。');
      },
    });
    return el('div', { className: 'card agents-config' }, [
      el('h2', { text: 'Agents 接入' }),
      ...rows,
      el('p', { className: 'sub', text: 'DSH、WorkBuddy、WorkBuddy AI、Qoder 的会话直接读取本机会话库，不需要安装 hook。' }),
      el('div', { className: 'row' }, [install, remove, clean]),
      el('p', { className: 'sub', text: '「移除 hook」保留已采集的会话；「彻底清理」连会话数据一起删。' }),
    ]);
  }

  function playEnter() {
    wrap.classList.remove('enter');
    void wrap.offsetWidth;
    wrap.classList.add('enter');
    clearTimeout(enterTimer);
    enterTimer = setTimeout(() => wrap.classList.remove('enter'), 760);
  }

  function render(animateTab = false) {
    const first = renderedTab === null;
    if (renderedTab === tab) scrollTops[tab] = body.scrollTop;
    renderedTab = tab;
    applyConfig({ config: cfg, show_names: cfg.show_names ?? (cfg.mode === 'touch') });
    for (const b of tabs.querySelectorAll('button')) {
      b.setAttribute('aria-pressed', String(b.dataset.tab === tab));
    }
    body.replaceChildren(noteNode);
    paintNote();
    if (tab === 'general') body.append(...appearanceCard(), statusCard());
    else if (tab === 'buttons') body.append(buttonsCard(), customCard());
    else body.append(agentManageCard(), agentsCard());
    updateActions();
    body.scrollTop = scrollTops[tab] || 0;
    requestAnimationFrame(() => {
      placeTabPill(first);
      for (const node of body.querySelectorAll('.seg')) positionSegPill(node);
    });
    if (animateTab && animationsOn()) {
      body.animate([
        { opacity: 0, transform: 'translateY(5px)' },
        { opacity: 1, transform: 'none' },
      ], { duration: 180, easing: 'ease-out' });
    }
    if (tab === 'agents' && !agentApps && !loadingApps) {
      loadingApps = true;
      invoke('agent_apps_status')
        .then(list => { agentApps = Array.isArray(list) ? list : []; })
        .catch(err => { console.error(err); agentApps = []; })
        .finally(() => {
          loadingApps = false;
          if (tab === 'agents') render();
        });
    }
  }

  function jump(edit) {
    const next = edit ? 'buttons' : 'general';
    const switched = tab !== next;
    if (switched) {
      scrollTops[tab] = body.scrollTop;
      tab = next;
    }
    render(switched);
    if (edit === true) {
      body.scrollTop = 0;
      body.querySelector('.manage input')?.focus({ preventScroll: true });
    } else {
      body.scrollTop = 0;
    }
    scrollTops[tab] = body.scrollTop;
  }

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape' && !e.defaultPrevented) closePanel();
  });
  // WebView2 建窗时宿主会先把焦点交给子视图。只在页面真正失焦后收起。
  let blurTimer;
  window.addEventListener('blur', () => {
    clearTimeout(blurTimer);
    blurTimer = setTimeout(() => {
      if (!document.hasFocus()) closePanel();
    }, 100);
  });
  window.addEventListener('focus', () => clearTimeout(blurTimer));
  await subscribe('settings-target', e => {
    clearTimeout(blurTimer);
    playEnter();
    jump(e.payload);
  });
  render();
  jump(state.settings_edit);
  requestAnimationFrame(playEnter);
  window.addEventListener('resize', () => {
    placeTabPill(true);
    for (const node of body.querySelectorAll('.seg')) positionSegPill(node);
  });
  const events = await subscribe('state', (e) => {
    const old = state;
    state = e.payload;
    if (!dirty && !saving && (state.config_gen !== cfgGen ||
        JSON.stringify([state.permission, state.issues]) !== JSON.stringify([old.permission, old.issues]))) {
      cfg = structuredClone(state.config);
      cfgGen = state.config_gen;
      render();
    }
  });
  await reportReady('settings', events);
  await refreshHooks();
  if (tab === 'agents') render();
}

if (label === 'strip') renderStrip();
else if (label === 'more') renderMore();
else if (label === 'agents') renderAgents();
else if (label === 'toast') renderToast();
else if (label === 'tip') renderTip();
else renderSettings();
