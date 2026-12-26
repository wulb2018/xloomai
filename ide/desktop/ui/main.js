'use strict';
const $ = id => document.getElementById(id);
const host = window.chrome.webview;
const send = (op, args = {}) => host.postMessage({op, ...args});
const input = $('prompt');
const panes = ['vault', 'surface', 'menu', 'pending', 'setup', 'activity', 'result'];
let mode = 'studio', state = 'idle', hasApp = false, config;
let topic = '', composing = false, queued = '';
const drafts = {studio: '', app: ''};

let files=[];
function listAttachments(){
  $('attachments').hidden=!files.length||mode!=='studio';
  $('attachments').replaceChildren(...files.map(path=>{
    const node=document.createElement('button');
    const screenshot=path.startsWith('data:image/png;base64,');
    node.title=screenshot?'发送时会把截图交给当前模型，点击移除':path;
    node.textContent=(screenshot?'粘贴的截图 · 将发给模型':path.split(/[\\/]/).pop())+'  ×';
    node.onclick=()=>{files=files.filter(p=>p!==path); listAttachments();};
    return node;
  }));
  layout();
}
function attach(list){
  if(state!=='idle'||mode!=='studio'||!list.length)return;
  host.postMessageWithAdditionalObjects({op:'files'},Array.from(list));
}
$('chooseFile').onclick=()=>{collapse();$('picker').click();};
$('picker').onchange=()=>{attach($('picker').files);$('picker').value='';};
window.addEventListener('dragover',e=>e.preventDefault());
window.addEventListener('drop',e=>{e.preventDefault();attach(e.dataTransfer.files);});
input.addEventListener('paste',async e=>{
  const list=e.clipboardData.files;
  if(!list.length)return;
  e.preventDefault();
  const item=list[0];
  if(!item.type.startsWith('image/')){attach(list);return;}
  if(state!=='idle'||mode!=='studio')return;
  try{
    const image=await createImageBitmap(item);
    const canvas=document.createElement('canvas');
    let factor=Math.min(1,1600/Math.max(image.width,image.height));
    let url;
    do{
      canvas.width=Math.max(1,Math.floor(image.width*factor));
      canvas.height=Math.max(1,Math.floor(image.height*factor));
      canvas.getContext('2d').drawImage(image,0,0,canvas.width,canvas.height);
      url=canvas.toDataURL('image/png');
      factor*=0.75;
    }while(url.length>720000);
    image.close();
    if(state==='idle' && mode==='studio'){
      files=[...files.filter(f=>!f.startsWith('data:image/')).slice(0,15),url];
      listAttachments();
    }
  }catch{show('无法粘贴图片，请另存后选择文件。',true);}
});
let pageWidth=434, pageHeight=490, dragSize;
function fit() {
  const check=$('window').hasAttribute('data-inspect');
  const width=$('surface').hidden ? 460 : pageWidth + (check ? 2 : 26);
  send('height', {width,height:Math.ceil($('window').getBoundingClientRect().height)});
}
function resizePage(width,height){
  pageWidth=Math.min(1600,Math.max(240,Math.round(width)||434));
  pageHeight=Math.min(1100,Math.max(200,Math.round(height)||490));
  $('page').style.maxWidth=pageWidth+'px';
  $('page').style.height='min('+pageHeight+'px, calc(var(--work-height) - 160px))';
  layout();
}
const grip=$('pageGrip');
grip.onpointerdown=e=>{
  if(e.button!==0)return;
  grip.setPointerCapture(e.pointerId);
  dragSize={x:e.screenX,y:e.screenY,w:pageWidth,h:pageHeight};
};
grip.onpointermove=e=>{
  if(dragSize && e.buttons===1)resizePage(dragSize.w+e.screenX-dragSize.x,dragSize.h+e.screenY-dragSize.y);
};
grip.onlostpointercapture=()=>{dragSize=null;};
grip.onkeydown=e=>{
  if(!e.key.startsWith('Arrow'))return;
  e.preventDefault();
  resizePage(pageWidth+({ArrowLeft:-20,ArrowRight:20}[e.key]||0),pageHeight+({ArrowUp:-20,ArrowDown:20}[e.key]||0));
};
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
  const playing=id==='surface' && !$('window').hasAttribute('data-inspect');
  $('appBar').hidden=!playing;
  $('window').toggleAttribute('data-app',playing);
  if(!playing)$('appInfo').open=false;
  $('mark').setAttribute('aria-expanded', String(id === 'menu'));
  if (id !== 'setup') $('secret').value = '';
  if(id!=='vault') $('vaultValue').value='';
  input.disabled = id === 'setup' || id === 'vault';
  $('action').disabled = input.disabled;
  layout();
}
function refresh() {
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
  $('heading').textContent = error ? '未完成' : mode === 'app' ? '应用' : 'X';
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
  listAttachments();
  state = 'idle';
  refresh();
  input.focus();
}
let inspecting, readout, watchdog, pendingPhoto;
function finishInspection(photo=''){
  if (!inspecting || calls.length || !readout) return;
  if(inspecting==='look' && pendingPhoto===undefined){
    pendingPhoto=++nextTicket;
    send('capture',{ticket:pendingPhoto});
    return;
  }
  unmountPage();
  progress('正在检查试用结果');
  send('observed',{data:readout,photo});
}
let mounted=false;
let calls=[], nextTicket=0, lastId=0;
function unmountPage(){
  clearTimeout(watchdog);
  mounted=false;
  inspecting=null;
  pendingPhoto=undefined;
  calls=[];
  lastId=0;
  $('window').removeAttribute('data-inspect');
  // 旧 WindowProxy 的迟到消息不能通过新页面的来源检查。
  const old=$('page'), fresh=old.cloneNode(false);
  old.onload=null;
  fresh.removeAttribute('src');
  old.replaceWith(fresh);
}
function sendNext(){
  if (calls.length) send('page', {name:calls[0].name, args:calls[0].args, ticket:calls[0].ticket});
}
function resolvePage(result){
  if(!mounted || !calls.length || calls[0].ticket!==result.pageTicket) return;
  const {id}=calls.shift();
  $('page').contentWindow.postMessage({id,ok:result.ok,error:result.error}, '*');
  sendNext();
  if (inspecting && readout) finishInspection();
}
$('cancelVault').onclick=()=>collapse();
$('vault').onsubmit=e=>{
  e.preventDefault();
  send('vault',{value:$('vaultValue').value});
  $('vaultValue').value='';
};
$('forgetVault').onclick=()=>send('vault',{forget:true});
function renderSurface(r){
  if(r.page.askDraft===true){
    const box=$('askDraft');
    $('draftText').textContent=r.page.description;
    clearTimeout(watchdog);
    box.returnValue='discard';
    box.onclose=()=>{
      if(inspecting)watchdog=setTimeout(stop,35000);
      send('chooseDraft',{allow:box.returnValue==='approve'});
      layout();
    };
    box.showModal();
    layout();
    return;
  }
  if(r.page.vault){
    state='idle';pane('vault');refresh();
    $('vaultName').textContent=r.page.name;
    $('vaultDetail').textContent=r.page.detail;
    $('vaultValue').focus();
    return;
  }
  if(r.page.idle){
    state='idle';
    refresh();
    if(queued){const next=queued;queued='';submit(next);}
    return;
  }
  if(r.page.pageTicket!==undefined){resolvePage(r.page);return;}
  if(!r.page.check && !r.page.methods)return;
  unmountPage();
  if(r.page.look){
    resizePage(r.page.look.width,r.page.look.height);
    grip.hidden=!r.page.look.resizable;
  }
  if(r.page.check){
    inspecting=r.page.check;
    readout='';
    pendingPhoto=undefined;
    mounted=true;
    $('window').dataset.inspect=inspecting;
    $('page').onload=()=>{
      $('page').onload=null;
      $('page').contentWindow.postMessage({check:inspecting,dark:r.page.dark},'*');
    };
    pane('surface');
    $('page').src='https://page.x/';
    watchdog=setTimeout(()=>{
      if(!inspecting)return;
      if(calls.length){stop();return;}
      readout='页面试用超时。';pendingPhoto=false;finishInspection();
    },35000);
    return;
  }
  state='idle';
  restoreQueue();
  calls=[];
  mounted=true;
  $('pageName').textContent=r.page.look?.title||r.page.name;
  $('pageName').title='应用信息 · '+r.text;
  $('releaseInfo').textContent=r.text;
  $('page').src='https://page.x/';
  $('page').title=r.page.name;
  pane('surface');
  refresh();
}
window.addEventListener('message',e=>{
  if(!mounted || e.source!==$('page').contentWindow || e.origin!=='null')return;
  const {id,name,args,toggle}=e.data||{};
  if(inspecting && typeof e.data?.observation==='string'){
    readout=e.data.observation.slice(0,20000);
    finishInspection();
    return;
  }
  if(toggle){changeMode();return;}
  if(!Number.isSafeInteger(id) || id<=lastId)return;
  lastId=id;
  if(typeof name!=='string' || !args || typeof args!=='object' || Array.isArray(args)){
    $('page').contentWindow.postMessage({id,error:'应用需要工具名和参数对象。'},'*');
    return;
  }
  if((!inspecting && state!=='idle')||$('surface').hidden || calls.length>=24){
    $('page').contentWindow.postMessage({id,error:'应用已切换或有其他操作正在执行。'},'*');
    return;
  }
  calls.push({id,name,args,ticket:++nextTicket});
  if(calls.length===1)sendNext();
});
$('back').onclick=()=>{ if(!calls.length)collapse(); };
function changeMode() {
  if (state !== 'idle' || !$('setup').hidden || !$('vault').hidden) return;
  if(mounted && mode==='studio'){
    if (!calls.length){
      if($('surface').hidden)pane('surface');
      else collapse();
    }
    return;
  }
  if (hasApp) modeTo(mode === 'studio' ? 'app' : 'studio');
  else if (config?.last) {
    state = 'busy'; topic = '上次的应用'; progress('正在打开应用'); send('resume');
  }
}

function menu() {
  if (state !== 'idle') return;
  $('appSetup').hidden = mode !== 'app';
  $('commands').hidden = mode === 'app';
  $('chooseFile').hidden=mode==='app';
  $('identity').textContent = mode === 'app' ? '应用' : 'X';
  $('toggle').hidden = !mounted && !hasApp && !config?.last;
  $('toggle').textContent = mode === 'app' ? '修改应用 · F2' : (mounted || hasApp) ? '返回应用 · F2' : '打开上次的应用';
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
document.querySelectorAll('[data-text]').forEach(b => b.onclick = () => submit(b.dataset.text));
$('toggle').onclick = changeMode;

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
  if(calls.length)return;
  const line = value.trim();
  if (!line || state !== 'idle') return;
  if(mode==='studio' && /^\/(模型|model)(?:\s|$)/.test(line)){
    const name=line.replace(/^\/(模型|model)/,'').trim();
    settings();
    if(!name)return;
    const matches=Object.entries(config.profiles).filter(([,models])=>models.includes(name));
    if(matches.length!==1){
      $('formError').textContent=matches.length?'多个厂商有这个模型，请选择厂商。':'没有保存过这个模型，请先配置。';
      return;
    }
    $('vendor').value=matches[0][0];
    vendorChanged();
    $('model').value=name;
    change('save',fields());
    return;
  }
  if (mode === 'studio' && ['/设置', '/settings'].includes(line)) { settings(); return; }
  state = 'busy';
  if(line==='/时钟'){ topic='定时任务';send('submit',{input:line,app:false});return; }
  topic = line.slice(0,70);
  progress(mode === 'app' ? '应用正在处理' : line === '/撤回' ? '正在恢复上一版' : '正在读取项目');
  const selected=mode==='studio' && !line.startsWith('/') ? files : [];
  send('submit', {app:mode === 'app', input:value,files:selected});
  if(selected.length){files=[];listAttachments();}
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
input.oncompositionstart = () => { interruptVoice(); composing = true; };
input.oncompositionend = () => composing = false;
input.oninput = () => {interruptVoice(); refresh();};
input.onkeydown = e => {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing && !composing && e.keyCode !== 229) {
    e.preventDefault(); enter();
  }
};
function stop() {
  if (state === 'recording' || state === 'dictating') {
    ++token; send('cancel'); state='idle'; refresh(); collapse();
  } else if (state === 'busy') {
    restoreQueue(); send('stop'); progress('正在停止');
  } else collapse();
}
document.addEventListener('keydown', e => {
  if($('askDraft').open)return;
  if (pendingTimer) hold();
  if (e.isComposing || composing) return;
  if($('vault').hidden && e.ctrlKey && e.key.toLowerCase()==='o' && mode==='studio' && state==='idle' && $('setup').hidden){
    e.preventDefault();$('chooseFile').click();return;
  }
  if (e.key === 'F2') { e.preventDefault(); changeMode(); }
  if (e.key === 'Escape') { e.preventDefault(); stop(); }
  if (e.altKey && e.code === 'Space') { e.preventDefault(); menu(); }
});
for (let i=0; i<24; ++i) $('wave').append(document.createElement('i'));
// Use elapsed capture time, not the UI timer. Only sustained activity starts a turn.
// A second phrase cancels the countdown while the same recording is still open.
let token = 0, detector, pendingTimer;
function hear(ms,volume) {
  const d = detector;
  const seconds = Math.floor(ms/1000);
  $('elapsed').textContent = Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0');
  const bars = $('wave').children;
  for (let i=0; i<bars.length; ++i) bars[i].style.height = bars[i+1]?.style.height || (4+24*volume)+'px';
  if (!config.pause) return;
  d.samples.push(volume);
  if (d.samples.length > 60) d.samples.shift();
  const sorted = [...d.samples].sort((a,b)=>a-b);
  const noise = sorted[Math.floor(sorted.length/6)];
  const threshold = Math.max(.13,Math.min(.42,noise+.09));
  if (volume >= threshold) {
    d.hits++;
    if (d.hits >= 3) d.started = true;
    d.last = ms;
  } else d.hits = 0;
  if (!d.started && ms >= 30000) {
    stop(); show('没有检测到持续说话，已停止录音。',true); return;
  }
  const remaining = Math.ceil((d.last+config.pause*1000-ms)/1000);
  $('listening').textContent = d.started && remaining<=Math.min(3,config.pause-1) ? Math.max(1,remaining)+' 秒后结束' : '正在听';
  if (d.started && remaining<=0) finishVoice();
}
function finishVoice() {
  state='dictating'; send('finish'); progress('正在识别语音');
}
function hold() {
  clearTimeout(pendingTimer);
  pendingTimer = undefined;
  if (!$('pending').hidden) pane();
}
function dictated(r) {
  if (r.error) return show(r.error,true);
  const text = r.text?.trim();
  if (!text) return show('没有识别到文字，请再试一次。',true);
  const changed = input.value.trim() || composing;
  input.value += text;
  state='idle'; refresh(); collapse();
  // Never auto-run a slash command, a truncated utterance or a mixed typed draft.
  if (r.capped) return show('已到录音时长上限，请确认文字后发送。');
  if (!config.pause || changed || /^[／/]/.test(text) || document.hidden || detector.interrupted) return;
  pane('pending');
  $('countdown').textContent = '2 秒后发送 · Esc 保留';
  pendingTimer = setTimeout(() => {
    $('countdown').textContent = '1 秒后发送 · Esc 保留';
    pendingTimer = setTimeout(() => {
      hold();
      if (state==='idle' && !document.hidden && !composing && input.value.trim()===text) enter();
    },1000);
  },1000);
}
$('edit').onclick = () => { hold(); input.focus(); };
document.addEventListener('pointerdown',e => {if (pendingTimer && !e.target.closest('#edit')) hold();}, true);
function interruptVoice() {
  if (detector && (state==='recording' || state==='dictating')) detector.interrupted = true;
  hold();
}
window.addEventListener('blur',interruptVoice);
document.addEventListener('visibilitychange',()=>{if (document.hidden) interruptVoice();});
$('cancelVoice').onclick = stop;
$('action').onclick = () => {
  hold();
  if (state === 'recording') finishVoice();
  else if (state !== 'idle') stop();
  else if (input.value.trim()) enter();
  else if (config) {
    topic = vendor(config.voice.selected)?.name || 'Windows 本机听写';
    state='recording'; pane(); refresh();
    detector = {samples:[],hits:0,last:0,started:false};
    $('listening').textContent = '正在听';
    $('elapsed').textContent = '0:00';
    send('record',{token:++token});
  }
};


host.addEventListener('message', ({data:r}) => {
  switch (r.event) {
    case 'files':
      if(!r.paths.length){show('无法获取文件路径，请选择磁盘中的文件。',true);break;}
      files=[...new Set([...files,...r.paths])].slice(0,16);listAttachments();input.focus();break;
    case 'dpi': layout(); break;
    case 'settings': {
      const changed = !!config;
      config = r;
      refresh();
      if (r.damaged && !changed) show('模型设置损坏，已离线打开。请从 X 菜单进入模型设置，核对后再恢复。',true);
      if (changed) {
        lockSettings(false);
        if (!$('setup').hidden) {
          settings(speech);
          $('feedback').textContent = '设置已保存。';
        }
      }
      break;
    }
    case 'rebuilt':
      $('feedback').textContent = '设置已重建。原文件备份在 ' + r.path;
      break;
    case 'probe': probed(r); break;
    case 'level':
      if (r.token===token && state==='recording') hear(r.ms,r.volume);
      break;
    case 'transcribing':
      if (r.token===token && state==='recording') {state='dictating'; progress('正在识别语音');}
      break;
    case 'dictated':
      if (r.token===token && (state==='recording' || state==='dictating')) {
        ++token; // Consume this recording once, including errors.
        dictated(r);
      }
      break;
    case 'phase':
      if(topic==='定时任务' && state==='busy')progress(r.text);
      else $('phase').textContent = r.text;
      break;
    case 'captured': if(inspecting==='look' && pendingPhoto && r.ticket===pendingPhoto)finishInspection(r.data); break;
    case 'unmount':
      unmountPage();
      break;
    case 'screen': renderSurface(r); break;
    case 'answer':
      show(r.text, false, r.review);
      if (queued && $('review').hidden) { const next=queued; queued=''; submit(next); }
      else { restoreQueue(); refresh(); }
      break;
    case 'app':
      unmountPage();restoreQueue(); hasApp=true; config.last=true; modeTo('app'); break;
    case 'stopped':
      unmountPage();
      hasApp=r.app;
      if (!hasApp) modeTo('studio');
      show('已停止。已经写入的内容不会自动撤回。');
      break;
    case 'error':
      if(r.pageTicket!==undefined){resolvePage({pageTicket:r.pageTicket,error:r.text}); break;}
      restoreQueue();
      if (!$('setup').hidden) { lockSettings(false); invalidate(); $('formError').textContent=r.text; }
      else show(r.text, true);
  }
});
refresh();
send('init');
setInterval(()=>{
  if(config?.selected && state==='idle' && mode==='studio' && !calls.length && !input.value &&
      !composing && !pendingTimer && $('surface').hidden && $('menu').hidden && $('setup').hidden &&
      $('vault').hidden && $('review').hidden && $('activity').hidden) submit('/时钟');
},30000);
