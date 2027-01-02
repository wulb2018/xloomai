'use strict';
let speech = false, ticket = 0, activeProbe = 0, saving = false, confirming = '';
const vendors = () => [...config.services,...config.custom];
const vendor = id => vendors().find(v => v.id === id);
const listener = id => config.listeners.find(l => l.id === id);
const selection = () => speech ? config.voice : config;
const presets = id => (speech ? listener(id)?.models : config.suggestions[id]) || [];
function invalidate() {
  if (activeProbe) send('cancelProbe', {ticket:activeProbe});
  activeProbe = 0;
  ++ticket;
  confirming = '';
  $('forget').textContent = '移除厂商';
  $('probe').disabled = $('fetchModels').disabled = false;
  $('feedback').textContent = $('formError').textContent = '';
}
$('language').onchange = () => {
  $('language').disabled = true;
  send('saveLanguage', {language:$('language').value});
};
function settings(voice = false) {
  if (!config || saving || state !== 'idle') return;
  pane('setup');
  speech = voice;
  $('repair').hidden = !config.damaged;
  $('modelFields').hidden = !!config.damaged;
  if (config.damaged) {
    invalidate();
    $('rebuild').textContent = '备份并重建设置';
    $('cancel').focus();
    return;
  }
  $('voiceTab').setAttribute('aria-pressed',String(voice));
  $('chatTab').setAttribute('aria-pressed',String(!voice));
  const choices = vendors().filter(v => !voice || listener(v.id) || (v.id.startsWith('custom-') && !v.anthropic));
  const local = voice ? 'Windows 本机听写' : '离线';
  $('vendorLabel').textContent = voice ? '识别服务' : '大模型厂商';
  $('vendor').replaceChildren(new Option(local,''),...choices.map(v => new Option(v.name,v.id)),new Option('+ 自定义厂商','new'));
  const {selected, profiles} = selection();
  $('using').textContent = `正在使用 ${selected ? (vendor(selected)?.name || selected) + ' · ' + profiles[selected]?.[0] : local}`;
  $('vendor').value = selected;
  $('pauseRow').hidden = !voice;
  $('pause').value = config.pause;
  vendorChanged();
  $('setup').scrollTop = 0;
  $('vendor').focus({preventScroll:true});
}
function renderNames(extra = []) {
  const id = $('vendor').value;
  const saved = selection().profiles[id] || [];
  const names = [...new Set([...saved,...presets(id),...extra])];
  $('choices').replaceChildren(...names.map(n => new Option(n,n)));
  $('saved').replaceChildren();
  for (const name of names.slice(0,Math.max(saved.length,6))) {
    const group = document.createElement('span');
    const pick = document.createElement('button');
    pick.type = 'button'; pick.textContent = pick.title = name;
    pick.classList.toggle('chosen',name === $('model').value);
    pick.onclick = () => {invalidate(); $('model').value = name; loadBudgets(); renderNames(extra);};
    group.append(pick);
    if (saved.includes(name)) {
      const remove = document.createElement('button');
      remove.type = 'button'; remove.textContent = '×'; remove.setAttribute('aria-label',`移除模型 ${name}`);
      remove.onclick = () => {
        if (confirming !== 'model:'+name) {
          confirming = 'model:'+name;
          $('formError').textContent = `再次点击 × 移除 ${name}，当前模型被移除后将切至下一项或本机默认。`;
        } else change('removeModel',{provider:id,model:name,voice:speech});
      };
      group.append(remove);
    }
    $('saved').append(group);
  }
}
function vendorChanged() {
  invalidate();
  const id = $('vendor').value, v = vendor(id);
  $('custom').hidden = id !== 'new';
  $('customName').value = $('base').value = $('secret').value = '';
  $('kindRow').hidden = speech;
  $('kind').value = v?.anthropic ? 'anthropic' : 'openai';
  $('effortRow').hidden = !v?.anthropic;
  $('effort').value = config.efforts[id] || '';
  $('remote').hidden = $('probe').hidden = !id;
  $('forget').hidden = !v || !(config.profiles[id] || config.voice.profiles[id] || id.startsWith('custom-') || config.keys.includes(id));
  $('keyRow').hidden = v ? !v.keyed : false;
  $('secret').placeholder = id === 'new' ? '本机服务可留空' : config.keys.includes(id) ? '已保存，留空沿用' : '粘贴厂商提供的 API key';
  const channel = listener(id);
  $('destination').textContent = v ? speech && !channel?.chat ? v.url.replace(/\/chat\/completions$/, '/audio/transcriptions') : v.url : '';
  $('model').value = selection().profiles[id]?.[0] || presets(id)[0] || '';
  loadBudgets();
  renderNames();
  $('notice').textContent = speech
    ? id ? `录音会发给所选识别服务，最长 ${channel?.seconds || 300} 秒。试一下只发送合成静音。` : '录音留在本机。识别文字按上方设置发送，继续说话会重新计时。'
    : id ? '开发时会发送需求、项目源码、测试和诊断。试一下仅发测试问候。' : '输入 /示例 即可在本机制作随手记。';
  if (v?.keyed) $('notice').textContent += ' 同一厂商共用凭据。';
}
function budgets() {
  if ($('budgets').hidden) return null;
  return {context:$('contextLimit').valueAsNumber,output:$('outputLimit').valueAsNumber,
    thinking:$('thinkingRow').hidden ? 0 : $('thinkingLimit').valueAsNumber};
}
function budgetHint() {
  const limits=budgets(), hint=$('budgetHint');
  if (!limits) return;
  const {context,output,thinking}=limits;
  const room=context-output-thinking;
  const valid=[$('contextLimit'),$('outputLimit'),$('thinkingLimit')].every(el=>!el.required || el.validity.valid);
  hint.classList.toggle('warn',!valid || room<=0);
  const windowSize=context>=1000 && context%1000===0 ? context/1000+'K' : context.toLocaleString();
  hint.textContent=!valid ? '请在各项允许的范围内填写整数。' :
    room<=0 ? '请给输入留出空间，最大输出与思考预算之和必须小于上下文窗口。' :
    `${windowSize} 窗口 · 预留后可输入约 ${room.toLocaleString()} tokens。接近 90% 时自动整理历史。有的模型上限更低，服务返回 400 时请调小最大输出。`;
}
function loadBudgets(reset=false) {
  const id=$('vendor').value, model=$('model').value.trim();
  const flash=id==='siliconflow' && model==='deepseek-ai/DeepSeek-V4.1-Flash';
  const saved=reset ? null : config.limits?.[id]?.[model];
  $('budgets').hidden=speech || !id;
  $('thinkingRow').hidden=!flash;
  $('contextLimit').max=flash ? 1048576 : 10000000;
  for (const [name,value] of [['contextLimit',saved?.context??400000],['outputLimit',saved?.output??32768],['thinkingLimit',saved?.thinking??4096]]) {
    const el=$(name);
    el.required=!$('budgets').hidden && (name!=='thinkingLimit' || flash);
    el.value=el.required ? value : '';
  }
  budgetHint();
}
function fields() {
  return {provider:$('vendor').value,model:$('model').value.trim(),secret:$('secret').value,voice:speech,
    name:$('customName').value.trim(),url:$('base').value.trim(),anthropic:$('kind').value === 'anthropic',
    limits:budgets(),effort:$('effort').value,pause:Number($('pause').value)};
}
function lockSettings(lock) {
  saving = lock;
  for (const el of $('setup').elements) el.disabled = lock;
}
function change(op,args) {
  if (saving) return;
  invalidate(); lockSettings(true); send(op,{...args,revision:config.revision}); $('secret').value = '';
}
function probe(list) {
  invalidate();
  $('probe').disabled = $('fetchModels').disabled = true;
  $('feedback').textContent = '正在连接…';
  activeProbe = ticket;
  send('probe',{...fields(),list,ticket,revision:config.revision});
}
function probed(r) {
  if (!activeProbe || r.ticket !== activeProbe || $('setup').hidden) return;
  activeProbe = 0;
  invalidate();
  if (r.result.error) $('formError').textContent = r.result.error;
  else if (r.result.models) {
    const list = r.result.models;
    renderNames(list);
    $('feedback').textContent = `已获取 ${list.length} 个模型，可在模型名称中搜索。`;
  } else $('feedback').textContent = r.result.status;
}
$('appSetup').onclick = $('chatTab').onclick = () => settings();
$('voiceTab').onclick = () => settings(true);
$('vendor').onchange = vendorChanged;
$('model').oninput = () => loadBudgets();
$('budgets').oninput = budgetHint;
$('budgetReset').onclick = () => {invalidate(); loadBudgets(true);};
$('kind').onchange = () => { $('effortRow').hidden = $('kind').value !== 'anthropic'; };
$('setup').oninput = invalidate;
$('probe').onclick = () => probe(false);
$('fetchModels').onclick = () => probe(true);
$('forget').onclick = () => {
  if (confirming !== 'vendor') {
    confirming = 'vendor';
    $('formError').textContent = '移除这家厂商的所有模型和系统凭据？预设名称会保留。';
    $('forget').textContent = '确认移除';
  } else change('forget',{provider:$('vendor').value});
};
$('rebuild').onclick = () => {
  if (!config.damaged || saving) return;
  if (confirming !== 'rebuild') {
    confirming = 'rebuild';
    $('rebuild').textContent = '确认备份并重建';
    $('formError').textContent = '重建后需要重新选择模型。';
    return;
  }
  change('rebuildSettings',{});
};
$('setup').onsubmit = e => {
  e.preventDefault();
  const limits=budgets();
  if (limits && limits.output+limits.thinking>=limits.context) {
    budgetHint(); $('contextLimit').focus(); return;
  }
  if (!config.damaged) change('save',fields());
};
