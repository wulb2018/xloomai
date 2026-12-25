'use strict';
const $ = id => document.getElementById(id);
const host = window.chrome.webview;
const send = (op, args = {}) => host.postMessage({op, ...args});
const input = $('prompt');
const panes = ['menu', 'setup', 'activity', 'result'];
let mode = 'studio', state = 'idle', hasApp = false, config;
let topic = '', composing = false, canceled = false, queued = '';
const drafts = {studio: '', app: ''};

function fit() {
  send('height', {height: Math.ceil($('window').getBoundingClientRect().height)});
}
// Reserve space for the open panel, then fit as many whole lines as the monitor allows.
const autoSize = CSS.supports('field-sizing', 'content');
function sizePrompt() {
  if (input.hidden || autoSize) return;
  input.style.height = 'auto';
  input.style.overflowY = 'hidden';
  input.style.height = input.scrollHeight + 'px';
  input.style.overflowY = '';
}
function layout() {
  const height = screen.availHeight;
  $('window').style.setProperty('--work-height', height + 'px');
  const panel = panes.map($).find(el => !el.hidden);
  const available = height - 50 - (panel?.getBoundingClientRect().height || 0);
  const line = parseFloat(getComputedStyle(input).lineHeight);
  input.style.maxHeight = Math.max(1, Math.floor(available / line)) * line + 'px';
  sizePrompt();
  fit();
}
const panelSizes = new ResizeObserver(layout);
panes.forEach(id => panelSizes.observe($(id)));
new ResizeObserver(fit).observe($('window'));
screen.addEventListener('change', layout);
layout();
function pane(id) {
  panes.forEach(name => $(name).hidden = name !== id);
  $('mark').setAttribute('aria-expanded', String(id === 'menu'));
  $('preferences').setAttribute('aria-expanded', String(id === 'setup'));
  if (id !== 'setup') $('secret').value = '';
  input.disabled = id === 'setup';
  $('action').disabled = id === 'setup';
}
function refresh() {
  $('preferences').disabled = state !== 'idle' || !config;
  const recording = state === 'recording';
  input.hidden = recording;
  $('hearing').hidden = !recording;
  input.placeholder = mode === 'app' ? '输入内容 · F2 修改应用' :
    state === 'busy' ? '输入补充要求，回车排队' : '想做一个什么软件？';
  sizePrompt();
  const action = state !== 'idle' ? 'stop' : input.value.trim() ? 'send' : 'mic';
  $('window').dataset.state = action;
  $('action').title = recording ? '结束听写' : action === 'stop' ? '停止' : action === 'send' ? '发送' : '语音输入';
  $('action').setAttribute('aria-label', $('action').title);
}
function show(message, error = false, review = false) {
  state = 'idle';
  pane('result');
  $('result').classList.toggle('error', error);
  $('heading').textContent = error ? '未完成' : mode === 'app' ? '应用' : 'X · 经纬';
  $('report').textContent = message || '已完成';
  $('report').classList.toggle('code', mode === 'studio' && message.includes('main.x\n'));
  $('report').scrollTop = 0;
  $('review').hidden = !review;
  $('copy').textContent = '复制';
  refresh();
  input.focus();
}
function progress(text) {
  pane('activity');
  $('phase').textContent = text;
  $('task').textContent = topic;
  refresh();
}
function modeTo(next) {
  if (mode !== next) {
    drafts[mode] = input.value;
    mode = next;
    input.value = drafts[next];
  }
  pane();
  state = 'idle';
  refresh();
  input.focus();
}
function changeMode() {
  if (state !== 'idle' || !$('setup').hidden) return;
  if (hasApp) modeTo(mode === 'studio' ? 'app' : 'studio');
  else if (config?.last) {
    state = 'busy'; topic = '上次的应用'; progress('正在打开应用'); send('resume');
  }
}

function menu() {
  if (state !== 'idle') return;
  $('commands').hidden = mode === 'app';
  $('identity').textContent = mode === 'app' ? '应用' : 'X · 经纬';
  $('toggle').hidden = !hasApp && !config?.last;
  $('toggle').textContent = mode === 'app' ? '修改应用 · F2' : hasApp ? '返回应用 · F2' : '打开上次的应用';
  pane($('menu').hidden ? 'menu' : null);
}
let press;
$('mark').onpointerdown = e => {
  if (e.button === 0) { press = [e.screenX, e.screenY]; $('mark').setPointerCapture(e.pointerId); }
};
$('mark').onpointermove = e => {
  if (press && e.buttons === 1 && Math.hypot(e.screenX - press[0], e.screenY - press[1]) > 3) {
    press = null;
    $('mark').releasePointerCapture(e.pointerId);
    send('drag');
  }
};
$('mark').onpointerup = () => { if (press) menu(); press = null; };
$('mark').onpointercancel = () => press = null;
$('mark').onclick = e => { if (!e.detail) menu(); };
$('mark').oncontextmenu = e => { e.preventDefault(); menu(); };
document.querySelectorAll('[data-op]').forEach(b => b.onclick = () => {
  if ($('menu').contains(b)) pane();
  send(b.dataset.op);
});
$('preferences').onclick = () => $('setup').hidden ? settings() : collapse();
document.querySelectorAll('[data-text]').forEach(b => b.onclick = () => submit(b.dataset.text));
$('toggle').onclick = changeMode;

function vendorChanged() {
  const id = $('vendor').value;
  const vendor = config.services.find(s => s.id === id);
  $('destination').textContent = vendor?.url || '仅使用本地命令';
  $('modelRow').hidden = !vendor;
  $('keyRow').hidden = !vendor || id === 'ollama';
  $('secret').value = '';
  const names = config.profiles[id] || [];
  $('model').value = names[0] || '';
  $('choices').replaceChildren(...names.map(n => new Option(n,n)));
  $('notice').textContent = vendor ? '开发时会发送需求、项目源码、测试和诊断给选中的模型。一次最多三轮请求。' : '输入 /示例 可在本机制作随手记。';
  $('formError').textContent = '';
}
function settings() {
  if (!config) return;
  pane('setup');
  $('vendor').replaceChildren(new Option('离线',''), ...config.services.map(s => new Option(s.name,s.id)));
  $('vendor').value = config.selected;
  vendorChanged();
  $('vendor').focus();
}
$('vendor').onchange = vendorChanged;
$('setup').onsubmit = e => {
  e.preventDefault();
  $('save').disabled = true;
  send('save', {provider:$('vendor').value, model:$('model').value.trim(), secret:$('secret').value});
  $('secret').value = '';
};
function collapse() { pane(); input.focus(); }
$('cancel').onclick = $('dismiss').onclick = collapse;
$('copy').onclick = () => {
  const range = document.createRange();
  range.selectNodeContents($('report'));
  const selection = window.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  const ok = document.execCommand('copy');
  $('copy').textContent = ok ? '已复制' : '请按 Ctrl+C';
  if (ok) selection.removeAllRanges();
};

function submit(value) {
  const line = value.trim();
  if (!line || state !== 'idle') return;
  if (mode === 'studio' && line === '/设置') { settings(); return; }
  state = 'busy';
  topic = line.slice(0,70);
  progress(mode === 'app' ? '应用正在处理' : line === '/撤回' ? '正在恢复上一版' : '正在读取项目');
  send('submit', {app:mode === 'app', input: value});
}
function enter() {
  if (!input.value.trim() || composing) return;
  if (state === 'busy' && mode === 'studio' && !input.value.trim().startsWith('/')) {
    queued += (queued ? '\n' : '') + input.value;
    input.value = '';
    $('task').textContent = '已排队 · ' + queued;
  } else if (state === 'idle') {
    const value = input.value;
    input.value = '';
    submit(value);
  }
  refresh();
}
function restoreQueue() {
  if (queued) { input.value = queued + (input.value ? '\n'+input.value : ''); queued = ''; }
}
input.oncompositionstart = () => composing = true;
input.oncompositionend = () => composing = false;
input.oninput = refresh;
input.onkeydown = e => {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing && !composing && e.keyCode !== 229) {
    e.preventDefault(); enter();
  }
};
function stop() {
  if (state === 'recording' || state === 'dictating') {
    canceled = true; send('cancel');
    progress('正在取消听写'); state = 'dictating';
  } else if (state === 'busy') {
    restoreQueue(); send('stop'); progress('正在停止');
  } else collapse();
}
document.addEventListener('keydown', e => {
  if (e.isComposing || composing) return;
  if (e.key === 'F2') { e.preventDefault(); changeMode(); }
  if (e.key === 'Escape') { e.preventDefault(); stop(); }
  if (e.altKey && e.code === 'Space') { e.preventDefault(); menu(); }
});
for (let i=0; i<24; ++i) $('wave').append(document.createElement('i'));
$('action').onclick = () => {
  if (state === 'recording') { state='dictating'; send('finish'); progress('正在本机识别'); }
  else if (state !== 'idle') stop();
  else if (input.value.trim()) enter();
  else {
    topic = 'Windows 本机听写';
    canceled = false; state='recording'; pane(); refresh();
    $('elapsed').textContent = '0:00';
    send('record');
  }
};

host.addEventListener('message', ({data:r}) => {
  switch (r.event) {
    case 'dpi': layout(); break;
    case 'settings': {
      const changed = !!config;
      config = r;
      refresh();
      $('save').disabled = false;
      if (changed) show(r.selected ? $('vendor').selectedOptions[0].text + ' · ' + r.profiles[r.selected][0] : '已切换到离线模式。');
      break;
    }
    case 'level':
      $('elapsed').textContent = Math.floor(r.seconds/60)+':'+String(r.seconds%60).padStart(2,'0');
      Array.from($('wave').children).forEach((el,i,list) => {
        el.style.height = list[i+1]?.style.height || (4+24*r.volume)+'px';
      });
      break;
    case 'transcribing': state = 'dictating'; progress('正在本机识别'); break;
    case 'dictated':
      if (!canceled && r.error) show(r.error,true);
      else {
        if (!canceled && r.text) input.value += r.text;
        state='idle'; refresh(); collapse();
      }
      break;
    case 'phase': $('phase').textContent = r.text; break;
    case 'answer':
      show(r.text, false, r.review);
      if (queued && $('review').hidden) { const next=queued; queued=''; submit(next); }
      else { restoreQueue(); refresh(); }
      break;
    case 'app':
      restoreQueue(); hasApp=true; config.last=true; modeTo('app'); break;
    case 'stopped':
      hasApp=r.app;
      if (!hasApp) modeTo('studio');
      show('已停止。已经写入的内容不会自动撤回。');
      break;
    case 'error':
      restoreQueue();
      if (!$('setup').hidden) { $('save').disabled=false; $('formError').textContent=r.text; }
      else show(r.text, true);
  }
});
refresh();
send('init');
