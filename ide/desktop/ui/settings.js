'use strict';
let speech = false, ticket = 0, saving = false, confirming = '';
const suggestions = {
  minimax: ['MiniMax-M4','MiniMax-M4-Highspeed','MiniMax-M3.1-Flash'],
  deepseek: ['deepseek-flash'], anthropic: ['claude-opus-5-6']
};
const vendors = () => [...config.services,...config.custom];
const vendor = id => vendors().find(v => v.id === id);
const listener = id => config.listeners.find(l => l.id === id);
const selection = () => speech ? config.voice : config;
function invalidate() {
  ++ticket;
  confirming = '';
  $('forget').textContent = '移除厂商';
  $('probe').disabled = $('fetchModels').disabled = false;
  $('feedback').textContent = $('formError').textContent = '';
}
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
  $('vendor').replaceChildren(new Option(local,''),...choices.map(v => new Option(v.name,v.id)),new Option('＋ 自定义厂商','new'));
  const {selected, profiles} = selection();
  $('using').textContent = '正在使用　' + (selected ? (vendor(selected)?.name || selected) + ' · ' + profiles[selected]?.[0] : local);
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
  const preset = speech ? listener(id)?.models : suggestions[id];
  const names = [...new Set([...saved,...(preset || []),...extra])];
  $('choices').replaceChildren(...names.map(n => new Option(n,n)));
  $('saved').replaceChildren();
  for (const name of names.slice(0,Math.max(saved.length,6))) {
    const group = document.createElement('span');
    const pick = document.createElement('button');
    pick.type = 'button'; pick.textContent = pick.title = name;
    pick.classList.toggle('chosen',name === $('model').value);
    pick.onclick = () => {invalidate(); $('model').value = name; renderNames(extra);};
    group.append(pick);
    if (saved.includes(name)) {
      const remove = document.createElement('button');
      remove.type = 'button'; remove.textContent = '×'; remove.setAttribute('aria-label','移除模型 '+name);
      remove.onclick = () => {
        if (confirming !== 'model:'+name) {
          confirming = 'model:'+name;
          $('formError').textContent = '再次点击 × 移除 '+name+'，当前模型被移除后将切至下一项或本机默认。';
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
  $('model').value = selection().profiles[id]?.[0] || (speech ? channel?.models : suggestions[id])?.[0] || '';
  renderNames();
  $('notice').textContent = speech
    ? id ? '录音会发给所选识别服务，最长 '+(channel?.seconds || 300)+' 秒。试一下只发送合成静音。' : '录音留在本机。识别文字按上方设置发送，继续说话会重新计时。'
    : id ? '开发时会发送需求、项目源码、测试和诊断。试一下仅发测试问候。' : '输入 /示例 即可在本机制作随手记。';
  if (v?.keyed) $('notice').textContent += ' 同一厂商共用凭据。';
}
function fields() {
  return {provider:$('vendor').value,model:$('model').value.trim(),secret:$('secret').value,voice:speech,
    name:$('customName').value.trim(),url:$('base').value.trim(),anthropic:$('kind').value === 'anthropic',
    effort:$('effort').value,pause:Number($('pause').value)};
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
  send('probe',{...fields(),list,ticket});
}
function probed(r) {
  if (r.ticket !== ticket || $('setup').hidden) return;
  invalidate();
  if (r.result.error) $('formError').textContent = r.result.error;
  else if (r.result.models) {
    const list = r.result.models;
    const audio = /asr|whisper|transcri|speech|sensevoice|paraformer|stt/i;
    list.sort((a,b) => Number(audio.test(b) === speech)-Number(audio.test(a) === speech));
    renderNames(list);
    $('feedback').textContent = '已获取 '+list.length+' 个模型，可在模型名称中搜索。';
  } else $('feedback').textContent = r.result.status;
}
$('appSetup').onclick = $('chatTab').onclick = () => settings();
$('voiceTab').onclick = () => settings(true);
$('vendor').onchange = vendorChanged;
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
$('setup').onsubmit = e => {e.preventDefault(); if (!config.damaged) change('save',fields());};
