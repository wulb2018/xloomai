'use strict';
const $ = id => document.getElementById(id);
const host = window.chrome.webview;
const send = (op, args = {}) => host.postMessage({op, ...args});
const input = $('prompt');
let dialogue=null;
const panes = ['dialogue', 'permissions', 'vault', 'surface', 'menu', 'pending', 'setup', 'activity', 'result'];
let mode = 'studio', state = 'idle', hasApp = false, config;
let topic = '', composing = false, queued = '';
const drafts = {studio: '', app: ''};

const receipts=[];
let treeChoice=null, treeReview=false;
$('allowTree').onchange=()=>{$('rememberListing').disabled=!$('allowTree').checked};
$('reviewTree').onclick=()=>{
  if(!treeChoice || !listingTicket || treeReview || state!=='idle' || mode!=='studio' || $('review').hidden)return;
  treeReview=true;
  $('treeCheck').hidden=false;
  $('allowTree').checked=false;
  $('rememberListing').disabled=true;
  const {root,page,write}=treeChoice;
  const {expires,evidence:{binding}}=page.offer;
  const policy=write?'允许新建文件，也允许反复改写已有文件，包括你以后修改的内容。每次改写先备份到 X-Recovery，备份失败不写入。不会授予读取正文的权限。':
    '允许读取并发送文件正文给模型，每份最多 24000 字符。不会授予写入权限。';
  $('permissionKind').value=write?'writeTree':'readTree';
  $('listingFacts').textContent=JSON.stringify(page,null,2);
  $('reviewTree').hidden=true;
  $('rememberListing').textContent=write?'允许目录写入 7 天':'允许目录读取 7 天';
  show(binding.scope.app+' · '+binding.purpose+'\n\n范围包括 '+root+' 及所有子目录中的普通 .txt 和 .md 文本，限 64 KiB。'+policy+'\n仅限同一项目版本与模型，不含删除和执行。请只选择自己独占且不含敏感信息的目录。到期时间为 '+new Date(expires).toLocaleString('zh-CN',{hour12:false})+'，可在授权记录中撤销。\n\n“仅这次”只针对本次文件请求。\n'+treeChoice.request,false,true);
};
let permissionRequest=0, permissionTicket=null, listingTicket=null;
$('rememberListing').onclick=()=>{
  if(!listingTicket || state!=='idle' || mode!=='studio' || $('review').hidden)return;
  if(treeReview && !$("allowTree").checked)return;
  state='busy';
  const ticket=treeReview?treeChoice.ticket:listingTicket;
  listingTicket=null;
  progress('正在重新核对目标和审批');
  send('rememberListing',{ticket});
};
function clearPermissionPage(){
  ++permissionRequest;
  permissionTicket=null;
  $('permissionFields').replaceChildren();
  $('permissionCard').hidden=$('permissionReview').hidden=true;
  $('permissionActions').hidden=false;
  for(const id of ['permissionApp','permissionState','permissionMessage','permissionIndex']) $(id).textContent='';
}
function readPermission(action){
  const ticket=permissionTicket;
  clearPermissionPage();
  $('permissionMessage').textContent=action==='withdraw'?'正在保存本地撤销记录…':'正在读取本地记录…';
  $('closePermissions').focus();
  send('permissions',{request:permissionRequest,action,ticket,kind:$('permissionKind').value});
}
$('permissionKind').onchange=()=>readPermission('open');
function renderPermission(r){
  if($('permissions').hidden || r.request!==permissionRequest)return;
  if(r.error){$('permissionMessage').textContent=r.error;return;}
  const page=r.page, item=page.record_seen;
  if(!item){$('permissionMessage').textContent='当前没有本地长期审批记录。';return;}
  const a=item.approval, b=a.binding, s=b.scope;
  permissionTicket=r.ticket;
  const localProvider={
    'connector-tool-v1':'xstudio-connector','local-program-v1':'xstudio-program','local-command-v1':'xstudio-command',
    'local-tree-read-v1':'xstudio-tree-read','local-tree-write-v1':'xstudio-tree-write',
    'local-directory-v1':'xstudio-local','local-read-file-v1':'xstudio-read',
    'local-create-file-v1':'xstudio-create','local-write-file-v1':'xstudio-write'
  };
  $('permissionMessage').textContent=item.withdrawal?
    (localProvider[s.provider]===s.principal?'本机授权已撤销，下次将重新询问。':'已在本地撤销。请另行核对提供方和已打开的资源。'):'';
  $('permissionApp').textContent=s.app;
  $('permissionState').textContent=({withdrawn:'本地已撤销',expired:'已过期',clock:'请核对系统时间',recorded:'已记录'})[page.state]||'待核对';
  const date=ms=>ms==null?'暂无':Number.isSafeInteger(ms)&&Number.isFinite(new Date(ms).valueOf())?new Date(ms).toLocaleString('zh-CN',{hour12:false}):'时间超出显示范围';
  const rows=[['操作',s.operation],['目标身份',s.object_key],['用途',b.purpose],['限制',s.limits],
    ['能力',b.capability],['工作目录',b.directory_key??'未指定'],['发布者或内容',s.publisher],
    ['使用者',s.principal],['提供方',s.provider],['批准时间',date(a.issued)],['到期时间',date(a.expires)],
    ['最后使用',date(a.last_used)],['策略版本',page.policy_text],['撤销代',page.generation_text],['记录编号',page.serial_text]];
  if(item.withdrawal)rows.push(['本地撤销',date(item.withdrawal.at)]);
  for(const [label,value] of rows){
    const dt=document.createElement('dt'),dd=document.createElement('dd');
    dt.textContent=label;dd.textContent=value;$('permissionFields').append(dt,dd);
  }
  $('permissionIndex').textContent=(page.index+1)+' / '+page.total;
  $('olderPermission').disabled=page.index===0;
  $('newerPermission').disabled=page.index+1>=page.total;
  $('withdrawPermission').disabled=!!item.withdrawal;
  $('permissionCard').hidden=false;
  $('permissions').scrollTop=0;
}
$('openPermissions').onclick=()=>{pane('permissions');readPermission('open');};
$('closePermissions').onclick=collapse;
$('olderPermission').onclick=()=>readPermission('older');
$('newerPermission').onclick=()=>readPermission('newer');
$('withdrawPermission').onclick=()=>{
  $('permissionActions').hidden=true;
  $('permissionReview').hidden=false;
  $('keepPermission').focus();
};
$('keepPermission').onclick=()=>{
  $('permissionReview').hidden=true;
  $('permissionActions').hidden=false;
  $('withdrawPermission').focus();
};
$('confirmWithdrawal').onclick=()=>{
  if(permissionTicket && !$('permissionReview').hidden)readPermission('withdraw');
};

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
  if(dialogue||state!=='idle'||mode!=='studio'||!list.length)return;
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
  if(dialogue)return;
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
    if(!dialogue && state==='idle' && mode==='studio'){
      files=[...files.filter(f=>!f.startsWith('data:image/')).slice(0,15),url];
      listAttachments();
    }
  }catch{show('无法粘贴图片，请另存后选择文件。',true);}
});
let pageWidth=434, pageHeight=490, dragSize;
function windowWidth() {
  if($('surface').hidden)return 460;
  return pageWidth + ($('window').hasAttribute('data-inspect') ? 2 : 26);
}
function fit() {
  const width=windowWidth();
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
  // During a DPI change WebView can report new pixel bounds at the previous scale.
  // Measure wrapping at the intended logical width before sizing the input.
  const width = windowWidth();
  $('window').style.width = Math.min(width, screen.availWidth || width) + 'px';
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
  if(id!=='result')$('residentList').querySelector('.residentDecision')?.remove();
  if (id !== 'setup' && !$('setup').hidden) invalidate();
  if(id!=='permissions' && !$('permissions').hidden){
    send('permissions',{action:'dismiss'});
    clearPermissionPage();
  }
  panes.forEach(name => $(name).hidden = name !== id);
  const playing=id==='surface' && !$('window').hasAttribute('data-inspect');
  $('appBar').hidden=!playing;
  $('window').toggleAttribute('data-app',playing);
  if(!playing)$('appInfo').open=false;
  $('mark').setAttribute('aria-expanded', String(id === 'menu'));
  if (id !== 'setup') $('secret').value = '';
  if(id!=='vault') $('vaultValue').value='';
  input.disabled = id === 'setup' || id === 'vault' || id === 'permissions';
  refreshAction();
  layout();
}
function refresh() {
  const recording = state === 'recording';
  input.hidden = recording;
  $('hearing').hidden = !recording;
  input.placeholder = mode === 'app' ? '输入内容 · F2 修改应用' :
    dialogue ? (dialogue.page.plan?'输入修改意见':'输入你的回答') :
    state === 'busy' ? '输入补充要求，回车排队' : '想做一个什么软件？';
  sizePrompt();
  refreshAction();
}
function refreshAction() {
  const recording = state === 'recording';
  const action = state !== 'idle' ? 'stop' : input.value.trim() ? 'send' : 'mic';
  $('window').dataset.state = action;
  const waiting = calls.length > 0 && action === 'send';
  $('action').disabled = input.disabled || waiting;
  $('action').title = waiting ? '应用处理完后可发送，输入已保留' : recording ? '结束听写' : action === 'stop' ? '停止' : action === 'send' ? '发送' : '语音输入';
  $('action').setAttribute('aria-label', $('action').title);
}
// Only the host's local task-list reply carries rows. Never parse model text as controls.
function showResidents(rows) {
  const list=$('residentList');
  const operations={
    output:['查看输出','/常驻输出'],
    verify:['核实终态','/核实常驻'],
    resume:['接续','/接续常驻','仅向原模型发送任务终态并继续对话，不发送命令输出。'],
    stop:['停止','/停止常驻','将请求结束此任务及其子进程。已产生的改动不会撤销。']
  };
  const active=()=>mode==='studio' && state==='idle' && !dialogue && !calls.length &&
    !$('result').hidden && !$('residentBoard').hidden;
  const button=(label,action)=>{
    const b=document.createElement('button');
    b.textContent=label;
    b.onclick=()=>{if(active() && list.contains(b))action();};
    return b;
  };
  $('heading').textContent='常驻任务 · '+rows.length;
  $('report').hidden=true;
  $('residentBoard').hidden=$('refreshResidents').hidden=false;
  if(!rows.length)list.textContent='暂无常驻任务。命令等待确认时，输入 /常驻 可查看转交说明。';
  for(const {task,description,actions} of rows){
    if(!/^task-[a-zA-Z0-9]{12}$/.test(task))continue;
    const item=document.createElement('div');
    item.className='residentItem';
    item.setAttribute('role','listitem');
    const line=document.createElement('div');
    line.className='row';
    const id=document.createElement('code');
    id.textContent=task;
    line.append(id);
    const status=document.createElement('div');
    status.className='sub';
    status.textContent=description;
    item.append(line,status);
    list.append(item);
    for(const key of actions){
      if(!Object.hasOwn(operations,key))continue;
      const [label,command,note]=operations[key];
      const run=()=>submit(command+' '+task);
      const choose=button(label,()=>{
        list.querySelector('.residentDecision')?.remove();
        if(!note)return run();
        const prompt=document.createElement('div');
        prompt.className='residentDecision';
        prompt.setAttribute('role','group');
        prompt.setAttribute('aria-label',label+' '+task);
        prompt.textContent=note;
        const buttons=document.createElement('div');
        buttons.className='row';
        const cancel=button('取消',()=>{prompt.remove();choose.focus();});
        const accept=button('确认'+label,run);
        accept.className='primary';
        buttons.append(cancel,accept);
        prompt.append(buttons);
        item.append(prompt);
        cancel.focus();
        prompt.scrollIntoView({block:'nearest'});
      });
      choose.setAttribute('aria-label',label+' '+task);
      line.append(choose);
    }
  }
  list.scrollTop=0;
  layout();
}
function show(message, error = false, review = false) {
  $('residentBoard').hidden=$('refreshResidents').hidden=true;
  $('residentList').replaceChildren();
  $('report').hidden=false;
  state = 'idle';
  pane('result');
  $('result').classList.toggle('error', error);
  $('heading').textContent = error ? '未完成' : mode === 'app' ? '应用' : 'X';
  $('report').textContent = message || '已完成';
  $('report').classList.toggle('code', mode === 'studio' && message.includes('main.x\n'));
  $('report').scrollTop = 0;
  $('review').hidden = !review;
  if(!review)$('listingDetails').hidden=true;
  $('copy').textContent = '复制';
  refresh();
  input.focus();
}
let coveredResult = false;
function progress(text) {
  // Several phases can replace one another before an empty timer check returns.
  if ($('activity').hidden) coveredResult = !$('result').hidden;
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
    send('capture',{ticket:pendingPhoto,document:pageDocument});
    return;
  }
  const source=pageDocument;
  unmountPage();
  progress('正在检查试用结果');
  send('observed',{document:source,data:readout,photo});
}
let mounted=false, pagePort=null, pageDocument=null, inspectionDark=false;
function currentPage(doc){
  return pageDocument && doc?.id===pageDocument.id && doc.generation===pageDocument.generation;
}
let calls=[], nextTicket=0, lastId=0;
// The application controller owns no IDE controls. Only its current window
// can supply page packets, and the editor still assigns every tool ticket.
let separate=null;
function mountView(id){
  const view=separate={id,ready:false,closed:false};
  pagePort={
    postMessage(reply){
      if(separate===view && !view.closed)send('viewReply',{windowId:id,reply});
    },
    close(){
      clearTimeout(view.timer);
      if(!view.closed)send('viewClose',{windowId:id});
      separate=null;
    }
  };
  view.timer=setTimeout(()=>{
    if(view===separate && !view.ready){
      send('viewClose',{windowId:id});
      viewClosed({windowId:id,failed:true});
    }
  },15000);
}
function viewClosed(r){
  if(!separate || separate.id!==r.windowId || separate.closed)return;
  separate.closed=true;
  clearTimeout(separate.timer);
  // Drop the queue. Drain only the already dispatched call, including a
  // possible draft prompt. Stopping the editor would cancel unrelated work.
  if(calls.length){
    calls.length=1;
    if($('askDraft').open)$('askDraft').close('discard');
  }else unmountPage(true);
  if(r.failed && state==='idle' && $('setup').hidden && $('vault').hidden &&
     $('permissions').hidden && ($('result').hidden || $('review').hidden)){
    show('未能打开预览窗口。应用可能已经启动，请先核实再重试。',true);
  }
}
function viewPacket({windowId,packet}){
  if(!separate || separate.id!==windowId || separate.closed || !mounted)return;
  if(Object.keys(packet||{}).length===1){
    if(packet.ready===true && !separate.ready){
      clearTimeout(separate.timer);
      separate.ready=true;
    }else if(packet.toggle===true){
      send('viewEditor',{windowId});
      if(!input.disabled && !$('askDraft').open)input.focus();
    }else if(packet.close===true){
      send('viewClose',{windowId});
      viewClosed({windowId});
    }
    return;
  }
  if(separate.ready)pageMessage({data:packet},pagePort);
}
function unmountPage(keepParallel=false){
  clearTimeout(watchdog);
  mounted=false;
  if(separate?.closed && pageDocument)send('detachPage',{document:pageDocument});
  pageDocument=null;
  if(!keepParallel)$('parallelBack').hidden=true;
  if(pagePort){pagePort.close();pagePort=null;}
  const draft=$('askDraft');
  if(draft.open){draft.onclose=null;draft.close('discard');}
  inspecting=null;
  pendingPhoto=undefined;
  calls=[];
  refreshAction();
  lastId=0;
  $('window').removeAttribute('data-inspect');
  // 旧 WindowProxy 的迟到消息不能通过新页面的来源检查。
  const old=$('page'), fresh=old.cloneNode(false);
  old.onload=null;
  fresh.removeAttribute('src');
  old.replaceWith(fresh);
}
function sendNext(){
  if(calls.length && currentPage(calls[0].message.document))send('page',{message:calls[0].message});
}
function resolvePage(result){
  if(!mounted || !calls.length || !currentPage(result.document) || calls[0].message.number!==result.pageTicket)return;
  if(separate?.closed){unmountPage(true);return;}
  const {id}=calls.shift();
  refreshAction();
  pagePort?.postMessage({id,ok:result.ok,error:result.error});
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
function showDialogue(page){
  // Text typed before the question appeared belongs to the next user turn.
  restoreQueue();
  const current=dialogue={page,draft:input.value};
  input.value='';
  listingTicket=null;
  $('review').hidden=true;
  $('dialogueTitle').textContent=page.plan?'确认计划':'需要你回答';
  $('dialogueBody').textContent=page.body;
  $('dialogueHint').textContent=page.plan?'在上方输入修改意见，或批准这份计划。':
    page.choices.length?'请选择一项，或在上方输入自己的回答。':'请在上方输入回答。';
  const buttons=$('dialogueActions');
  buttons.replaceChildren();
  function add(label,action,index=-1){
    const button=document.createElement('button');
    button.type='button';
    button.textContent=label;
    if(action==='approve')button.className='primary';
    button.onclick=()=>replyDialogue(current,action,index);
    buttons.append(button);
  }
  if(page.plan)add('照这个做','approve');
  else page.choices.forEach((label,index)=>add(label,'choice',index));
  add('取消本轮','cancel');
  state='idle';
  pane('dialogue');
  $('dialogue').scrollTop=0;
  refresh();
  input.focus();
}
function replyDialogue(current,action,index=-1){
  if(!current || current!==dialogue || state!=='idle' || composing || calls.length)return;
  const text=action==='text'?input.value.trim():'';
  if(action==='text' && !text)return;
  const {page,draft}=current;
  dialogue=null;
  // A choice carries only an index. Never run a label as a slash command.
  const rest=action==='text'?'':input.value;
  input.value=[draft,rest].filter(Boolean).join('\n');
  $('dialogueActions').replaceChildren();
  topic=page.plan?'计划':'回答';
  state='busy';
  progress(action==='cancel'?'正在取消':'正在继续');
  send('submit',{app:false,input:'',files:[],dialogue:{serial:page.serial,action,index,text}});
}
function renderSurface(r){
  if(r.page.dialogue){showDialogue(r.page.dialogue);return;}
  if(r.page.askDraft===true){
    const source=r.page.request;
    if(source ? !currentPage(source.document) || source.number!==calls[0]?.message.number : calls.length)return;
    if(separate?.closed && calls.length){
      send('chooseDraft',{allow:false,ticket:r.page.decision,request:source});
      return;
    }
    if(separate && calls.length)send('viewEditor',{windowId:separate.id});
    const box=$('askDraft');
    $('draftText').textContent=r.page.description;
    clearTimeout(watchdog);
    box.returnValue='discard';
    box.onclose=()=>{
      if(inspecting)watchdog=setTimeout(stop,35000);
      send('chooseDraft',{allow:box.returnValue==='approve',ticket:r.page.decision,request:source});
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
    if (!$('activity').hidden) pane(coveredResult ? 'result' : null);
    refresh();
    if(queued){const next=queued;queued='';submit(next);}
    return;
  }
  if(r.page.pageTicket!==undefined){resolvePage(r.page);return;}
  if(!r.page.check && !r.page.methods)return;
  unmountPage();
  const doc=r.page.document;
  if(!Number.isSafeInteger(doc?.generation) || doc.generation<1 || !Number.isSafeInteger(doc.id) ||
     (r.page.separate===true ? doc.id<2 || doc.id!==r.page.windowId : doc.id!==1)){
    show('无法确认预览窗口。请成套更新 X 桌面。',true);
    return;
  }
  pageDocument=doc;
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
    inspectionDark=r.page.dark;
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
  $('returnBase').hidden=!r.page.parallel;
  const title=r.page.look?.title||r.page.name;
  $('pageName').textContent=r.page.parallel?'并行 · 第 '+r.page.parallel+' 版 · '+title:title;
  $('pageName').title='应用信息 · '+r.text;
  $('releaseInfo').textContent=r.text;
  if(r.page.separate===true){
    mountView(doc.id);
    $('parallelBack').hidden=!r.page.parallel;
    if(r.page.switched)show(r.text);
    else {collapse();refresh();}
    return;
  }
  $('page').src='https://page.x/';
  $('page').title=r.page.name;
  pane('surface');
  $('appInfo').open=r.page.switched===true;
  refresh();
}
window.addEventListener('message',e=>{
  if(!mounted || separate || e.source!==$('page').contentWindow || e.origin!=='null')return;
  // A WindowProxy survives same-frame navigation. Keep the actual document's port.
  if(e.data?.attach!==true || e.ports.length!==1)return;
  const port=e.ports[0];
  if(pagePort){
    port.close();
    unmountPage();
    send('stop');
    return;
  }
  pagePort=port;
  port.onmessage=event=>{
    if(mounted && pagePort===port)pageMessage(event,port);
  };
  if(inspecting)port.postMessage({check:inspecting,dark:inspectionDark});
});
function pageMessage(e,port){
  const {id,name,args,toggle}=e.data||{};
  if(inspecting && Object.keys(e.data||{}).length===1 && typeof e.data?.observation==='string'){
    if(readout || pendingPhoto!==undefined)return;
    readout=e.data.observation.slice(0,20000);
    finishInspection();
    return;
  }
  if(toggle===true && Object.keys(e.data).length===1){changeMode();return;}
  if(!Number.isSafeInteger(id) || id<=lastId)return;
  lastId=id;
  if(Object.keys(e.data).length!==3 || typeof name!=='string' || !args || typeof args!=='object' || Array.isArray(args)){
    port.postMessage({id,error:'应用需要工具名和参数对象。'});
    return;
  }
  const unavailable=separate ? dialogue || separate.closed || !$('setup').hidden || !$('vault').hidden ||
    !$('permissions').hidden || (!$('result').hidden && !$('review').hidden) : $('surface').hidden;
  if((inspecting ? !!readout : state!=='idle') || unavailable || calls.length>=24){
    port.postMessage({id,error:'应用已切换或有其他操作正在执行。'});
    return;
  }
  let payload;
  try {
    payload=JSON.stringify({name,args});
    const idLength=('"id":'+id+',').length;
    if(new TextEncoder().encode(payload).length+idLength>1048576)throw Error();
  } catch {
    port.postMessage({id,error:'应用请求无法编码或超过 1 MiB。'});
    return;
  }
  // The untrusted frame supplies only the payload and its local reply id.
  const message={version:1,document:pageDocument,number:++nextTicket,action:'call',payload,cancel:false};
  calls.push({id,message});
  if(calls.length===1){
    hold();
    refreshAction();
    sendNext();
  }
}
$('back').onclick=()=>{ if(!calls.length)collapse(); };
function changeMode() {
  if (dialogue || state !== 'idle' || !$('setup').hidden || !$('vault').hidden || !$('permissions').hidden) return;
  if(separate){
    if(!separate.closed){
      if(!$('menu').hidden)collapse();
      send('viewFocus',{windowId:separate.id});
    }
    return;
  }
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
  if (dialogue || state !== 'idle') return;
  $('appSetup').hidden = mode !== 'app';
  $('commands').hidden = mode === 'app';
  $('openPermissions').hidden = !config?.permissionHistory;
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

function collapse() { pane(dialogue?'dialogue':null); input.focus(); }
$('cancel').onclick = $('dismiss').onclick = collapse;
$('copy').onclick = () => {
  const range = document.createRange();
  const tasks=!$('residentBoard').hidden;
  range.selectNodeContents(tasks ? $('residentList') : $('report'));
  const selection = window.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  const copyReport=e=>{
    e.clipboardData.setData('text/plain',$('report').textContent);
    e.preventDefault();
  };
  if(tasks)document.addEventListener('copy',copyReport);
  let ok;
  try{ok=document.execCommand('copy');}
  finally{document.removeEventListener('copy',copyReport);}
  $('copy').textContent = ok ? '已复制' : '请按 Ctrl+C';
  if (ok) selection.removeAllRanges();
};

function submit(value) {
  if(dialogue || calls.length)return;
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
  if (mode === 'studio' && line==='/授权记录') {
    if(config?.permissionHistory)$('openPermissions').click();
    else show('当前安装不包含本地授权记录。',true);
    return;
  }
  if (mode === 'studio' && ['/设置', '/settings'].includes(line)) { settings(); return; }
  state = 'busy';
  if (mode === 'studio' && line === '/时钟') {
    topic = '定时任务';
    refreshAction();
    send('submit', {input:line, app:false});
    return;
  }
  topic = line.slice(0,70);
  progress(mode === 'app' ? '应用正在处理' : line === '/撤回' ? '正在恢复上一版' : '正在读取项目');
  const selected=mode==='studio' && !line.startsWith('/') ? files : [];
  send('submit', {app:mode === 'app', input:value,files:selected, ticket:line==='/确认'?listingTicket:null});
  if(selected.length){files=[];listAttachments();}
}
function enter() {
  if (!input.value.trim() || composing) return;
  if (state === 'busy' && mode === 'studio' && !input.value.trim().startsWith('/')) {
    queued += (queued ? '\n' : '') + input.value;
    input.value = '';
    $('task').textContent = '已排队 · ' + queued;
  } else if (state === 'idle') {
    if (calls.length) return;
    if(dialogue){
      const line=input.value.trim();
      const action=line==='/取消'?'cancel':dialogue.page.plan && line==='/确认'?'approve':'text';
      if(action!=='text')input.value='';
      replyDialogue(dialogue,action);
      return;
    }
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
    turn.cancel(); state='idle'; refresh(); collapse();
  } else if (state === 'busy') {
    restoreQueue(); send('stop'); progress('正在停止');
  } else if(dialogue)replyDialogue(dialogue,'cancel');
  else collapse();
}
document.addEventListener('keydown', e => {
  if($('askDraft').open)return;
  if(e.key==='Escape' && !$('result').hidden && document.querySelector('.residentDecision')){
    e.preventDefault();document.querySelector('.residentDecision button').click();return;
  }
  if(!$('permissions').hidden && e.key==='Escape' && !$('permissionReview').hidden){
    e.preventDefault();$('keepPermission').click();return;
  }
  if (turn.pending()) hold();
  if (e.isComposing || composing) return;
  if(!dialogue && $('permissions').hidden && $('vault').hidden && e.ctrlKey && e.key.toLowerCase()==='o' && mode==='studio' && state==='idle' && $('setup').hidden){
    e.preventDefault();$('chooseFile').click();return;
  }
  if (e.key === 'F2') { e.preventDefault(); changeMode(); }
  if (e.key === 'Escape') { e.preventDefault(); stop(); }
  if (e.altKey && e.code === 'Space') { e.preventDefault(); menu(); }
});
for (let i=0; i<24; ++i) $('wave').append(document.createElement('i'));
const turn = dictation({
  send,
  editor:()=>({text:input.value,safe:!document.hidden && document.hasFocus() && !composing &&
    !dialogue && !files.length && !calls.length && $('setup').hidden && $('menu').hidden && $('vault').hidden && $('permissions').hidden && state!=='busy'}),
  render(r) {
    if (r.remaining!==undefined) {
      const seconds=Math.ceil(r.remaining/1000);
      $('listening').textContent=seconds && seconds<=Math.min(3,config.pause-1) ? seconds+' 秒后结束' : '正在听';
      return;
    }
    const seconds=Math.floor(r.ms/1000), bars=$('wave').children;
    $('elapsed').textContent=Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0');
    for(let i=0;i<bars.length;i++) bars[i].style.height=bars[i+1]?.style.height || (4+24*r.volume)+'px';
  },
  finish(token) {
    state='dictating';send('finish',{token});progress('正在识别语音');
  },
  append(text,capped) {
    input.value+=text;
    state='idle';refresh();collapse();
    if(capped)show('已到录音时长上限，请确认文字后发送。');
  },
  countdown(seconds) {
    pane('pending');$('countdown').textContent=seconds+' 秒后发送 · Esc 保留';
  },
  clear() { if(!$('pending').hidden)pane(); },
  submit:()=>enter(),
  fail:message=>show(message,true)
});
function hold(){if(turn.pending())turn.interrupt();}
function interruptVoice(){turn.interrupt();}
$('edit').onclick=()=>{hold();input.focus();};
document.addEventListener('pointerdown',hold,true);
window.addEventListener('blur',interruptVoice);
document.addEventListener('visibilitychange',()=>{if (document.hidden) interruptVoice();});
$('cancelVoice').onclick = stop;
$('action').onclick = () => {
  hold();
  if (state === 'recording') turn.manual();
  else if (state !== 'idle') stop();
  else if (input.value.trim()) enter();
  else if (config) {
    topic = vendor(config.voice.selected)?.name || 'Windows 本机听写';
    state='recording'; pane(); refresh();
    $('listening').textContent = '正在听';
    $('elapsed').textContent = '0:00';
    turn.start();
  }
};


host.addEventListener('message', ({data:r}) => {
  switch (r.event) {
    case 'writeReceipt': {
      const at=new Date().toLocaleString('zh-CN',{hour12:false});
      receipts.unshift(at+' · '+(r.confirmed?'已写入':'结果待核对')+'\n'+r.path+'\n'+r.detail);
      receipts.length=Math.min(receipts.length,20);
      $('writeReceipts').textContent=receipts.join('\n\n');
      $('writeHistory').hidden=false;
      break;
    }
    case 'permissions': renderPermission(r); break;
    case 'files':
      if(dialogue)break;
      if(!r.paths.length){show('无法获取文件路径，请选择磁盘中的文件。',true);break;}
      files=[...new Set([...files,...r.paths])].slice(0,16);listAttachments();input.focus();break;
    case 'dpi': layout(); break;
    case 'windowMenu':
      for(const button of $('menu').querySelectorAll('[data-op]')){
        const label = r.items?.[button.dataset.op];
        button.hidden = typeof label !== 'string' || !label;
        if(!button.hidden)button.textContent = label;
      }
      if(!$('menu').hidden)layout();
      break;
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
    case 'level': case 'transcribing': case 'dictated': case 'dictation':
      turn.receive(r); break;
    case 'phase':
      if(topic==='定时任务' && state==='busy')progress(r.text);
      else $('phase').textContent = r.text;
      break;
    case 'viewPacket': viewPacket(r);break;
    case 'viewClosed': viewClosed(r);break;
    case 'captured': if(inspecting==='look' && currentPage(r.document) && pendingPhoto && r.ticket===pendingPhoto)finishInspection(r.data); break;
    case 'unmount':
      unmountPage();
      break;
    case 'screen': renderSurface(r); break;
    case 'answer':
      listingTicket=r.listing?.ticket??null;
      treeReview=false;
      $('treeCheck').hidden=true;
      $('rememberListing').disabled=false;
      treeChoice=r.listing?.tree?{...r.listing.tree,request:r.text}:null;
      $('reviewTree').hidden=!treeChoice;
      $('rememberListing').textContent='允许 7 天';
      $('rememberListing').hidden=!listingTicket;
      $('approveAction').dataset.text = r.resident ? '/确认常驻' : '/确认';
      $('approveAction').textContent = r.resident ? '确认常驻' : listingTicket ? '仅这次' : '确认';
      $('listingDetails').hidden=!listingTicket;
      $('listingDetails').open=false;
      $('listingFacts').textContent=listingTicket ? JSON.stringify(r.listing.page,null,2) : '';
      if(listingTicket && r.listing.connector){
        const {details:d,stage,page,declaration}=r.listing.page;
        const inspect=stage==='inspect';
        $('permissionKind').value='connector';
        $('rememberListing').textContent=inspect?'核对工具':'信任并允许 7 天';
        const summary=d.app+' · '+d.server+' / '+d.tool+'\n'+d.command+'\n启动参数 '+JSON.stringify(d.argv)+'\n工具参数 '+JSON.stringify(d.args)+'\n结果发给 '+d.address+' 的 '+d.model;
        const notice='仅限你已核实的独立、只读、非敏感程序。程序以当前用户权限运行，可读取部分系统环境。不要信任脚本、解释器或依赖可变文件的命令。';
        const policy=inspect?'“核对工具”会先启动服务读取声明，不调用工具。':('服务声明只读、无破坏性且不访问外界。请独立核实，声明不保证实际行为。\n允许后，可重复启动此程序并调用同一工具和参数，直到 '+new Date(page.offer.expires).toLocaleString('zh-CN',{hour12:false})+'。停止运行会收回授权。');
        show(summary+'\n\n'+notice+'\n'+policy+'\n“仅这次”按普通方式调用，不保存决定。\n程序 SHA-256 '+d.image+(declaration?'\n声明 SHA-256 '+declaration:''),false,true);
      }else if(listingTicket){
        const {offer}=r.listing.page, b=offer.evidence.binding;
        const expiry=new Date(offer.expires).toLocaleString('zh-CN',{hour12:false});
        if(r.listing.native){
          const n=r.listing.native, command=b.scope.provider==='local-command-v1';
          $('permissionKind').value=command?'command':'program';
          const details=JSON.parse(b.scope.limits)[1];
          const intro=command?'前台命令 · '+n.command:'前台程序';
          show(b.scope.app+' · '+intro+'\n'+b.purpose+'\n参数 '+JSON.stringify(n.args)+'\n程序 SHA-256 '+details[5]+'\n\n“允许 7 天”只直接运行安装目录中此版本的程序，参数和目录固定，空环境和空输入，限 5 秒，不转后台。运行中停止也会撤销本项。到期时间为 '+expiry+'。\n\n仅这次沿用普通确认方式。\n'+r.text,false,true);
        }else if(['local-create-file-v1','local-write-file-v1'].includes(b.scope.provider)){
          const create=b.scope.provider==='local-create-file-v1';
          $('permissionKind').value=create?'create':'write';
          const title=create?'新建文件':'改写文件';
          const policy=create?'该名称空缺时可新建文件，不能覆盖已有文件。文件被移走或删除后，可以用不同内容重新创建。':
            '可多次改写同一个文件，包括你之后的修改。每次先在同目录 X-Recovery 保存旧内容，备份失败不写入。新旧内容均限 64 KiB。';
          show(b.scope.app+' · '+title+'\n'+b.purpose+'\n\n'+policy+'\n选择“允许 7 天”，同一项目版本和模型以后可写入不同的文本，限 64 KiB。请只授权自己独占的非敏感位置。到期时间为 '+expiry+'，可在授权记录中撤销。\n\n本次请求\n'+r.text.split('\n').slice(2,-1).join('\n'),false,true);
        }else if(b.scope.provider==='local-read-file-v1'){
          $('permissionKind').value='read';
          show(b.scope.app+' · 读取文件正文\n'+b.purpose+'\n\n仅对自己控制的普通目录中不含敏感信息的文件选择“允许 7 天”。同一项目版本和模型可读取该文件之后的修改，限 64 KiB 的 UTF-8 文本，最多发送 24000 字符。不能读取同目录其他文件。授权到 '+expiry+'，可在授权记录中撤销。',false,true);
        }else{
          $('permissionKind').value='names';
          show(b.scope.app+' · 列出目录\n'+b.purpose+'\n\n选择“允许 7 天”，同一项目版本和模型可自动获取本层名称，不读取内容。授权到 '+expiry+'，可在授权记录中撤销。仅这次按普通目录请求执行，包含大小和修改时间。',false,true);
        }
      }else{
        show(r.text, false, r.review);
        if(Array.isArray(r.residentRows) && !r.review)showResidents(r.residentRows);
      }
      if (queued && $('review').hidden) { const next=queued; queued=''; submit(next); }
      else { restoreQueue(); refresh(); }
      break;
    case 'app':
      unmountPage();restoreQueue(); hasApp=true; config.last=true; modeTo('app');
      if (r.warning) show(r.warning);
      break;
    case 'stopped':
      unmountPage();
      hasApp=r.app;
      if (!hasApp) modeTo('studio');
      show('已停止。已写入的内容不会自动撤回，已发出的请求可能仍在处理。');
      break;
    case 'error':
      if(r.pageTicket!==undefined){resolvePage({document:r.document,pageTicket:r.pageTicket,error:r.text}); break;}
      restoreQueue();
      if (!$('setup').hidden) { lockSettings(false); invalidate(); $('formError').textContent=r.text; }
      else show(r.text, true);
  }
});
refresh();
send('init');
setInterval(()=>{
  if(!dialogue && config?.selected && state==='idle' && mode==='studio' && !calls.length && !input.value &&
      !composing && !turn.pending() && ($('result').hidden || !$('residentList').querySelector('.residentDecision')) &&
      $('surface').hidden && $('menu').hidden && $('setup').hidden &&
      $('permissions').hidden && $('vault').hidden && $('review').hidden && $('activity').hidden) submit('/时钟');
},30000);
