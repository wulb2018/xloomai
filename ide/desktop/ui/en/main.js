'use strict';
const $ = id => document.getElementById(id);
const send = (op, args = {}) => windowChannel.send({op, ...args});
const input = $('prompt');
let dialogue=null;
const panes = ['dialogue', 'permissions', 'vault', 'surface', 'menu', 'pending', 'setup', 'activity', 'result'];
let mode = 'studio', state = 'idle', hasApp = false, config;
let topic = '', composing = false, queued = '';
const drafts = {studio: '', app: ''};
// Inside a delivered program this window belongs to the program's own window.
// It comes up when there is something to see and is otherwise put away.
let editing = false;
const raise = () => { if(config?.companion)send('raise'); };
function tellWorking() {
  if(!config?.companion)return;
  const asked = !!dialogue || (!$('result').hidden && !$('review').hidden);
  const now = asked || state === 'busy' && !!topic && topic !== 'Scheduled tasks';
  if(now !== editing)send('working', {on: editing = now});
}

const receipts=[];
let treeChoice=null, treeReview=false;
$('allowTree').onchange=()=>{$('rememberListing').disabled=!$('allowTree').checked};
$('reviewTree').onclick=()=>{
  if(!treeChoice || !listingTicket || treeReview || state!=='idle' || mode!=='studio' || $('review').hidden)return;
  treeReview=true;
  $('treeCheck').hidden=false;
  $('allowTree').checked=false;
  $('rememberListing').disabled=true;
  const {page,prompt}=treeChoice;
  $('permissionKind').value=prompt.kind;
  $('listingFacts').textContent=JSON.stringify(page,null,2);
  $('reviewTree').hidden=true;
  $('rememberListing').textContent=prompt.label;
  show(approvalText(page,prompt)+'\n\n“Just once” applies only to this file request.\n'+treeChoice.request,false,true);
};
function approvalText(page,prompt,extra=''){
  const {expires,evidence:{binding}}=page.offer;
  const expiry=new Date(expires).toLocaleString('en',{hour12:false});
  return binding.scope.app+' · '+prompt.title+'\n'+binding.purpose+extra+'\n\n'+prompt.policy+
    `\nExpires ${expiry}. Revoke it in Permissions.`;
}
let permissionRequest=0, permissionTicket=null, listingTicket=null;
$('rememberListing').onclick=()=>{
  if(!listingTicket || state!=='idle' || mode!=='studio' || $('review').hidden)return;
  if(treeReview && !$("allowTree").checked)return;
  state='busy';
  const ticket=treeReview?treeChoice.ticket:listingTicket;
  listingTicket=null;
  progress('Rechecking the target and approval');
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
  $('permissionMessage').textContent=action==='withdraw'?'Saving local revocation…':'Reading local records…';
  $('closePermissions').focus();
  send('permissions',{request:permissionRequest,action,ticket,kind:$('permissionKind').value});
}
$('permissionKind').onchange=()=>readPermission('open');
function renderPermission(r){
  if($('permissions').hidden || r.request!==permissionRequest)return;
  if(r.error){$('permissionMessage').textContent=r.error;return;}
  const page=r.page, item=page.record_seen;
  if(!item){$('permissionMessage').textContent='No saved approvals on this device.';return;}
  const a=item.approval, b=a.binding, s=b.scope;
  permissionTicket=r.ticket;
  $('permissionMessage').textContent=page.note;
  $('permissionApp').textContent=s.app;
  $('permissionState').textContent=({withdrawn:'Revoked locally',expired:'Expired',clock:'Check the system time',recorded:'Recorded'})[page.state]||'Review';
  const date=ms=>ms==null?'None':Number.isSafeInteger(ms)&&Number.isFinite(new Date(ms).valueOf())?new Date(ms).toLocaleString('en',{hour12:false}):'Time outside display range';
  const rows=[['Action',s.operation],['Target identity',s.object_key],['Purpose',b.purpose],['Limits',s.limits],
    ['Capability',b.capability],['Working directory',b.directory_key??'Unspecified'],['Publisher or content',s.publisher],
    ['User',s.principal],['Provider',s.provider],['Approved',date(a.issued)],['Expires',date(a.expires)],
    ['Last used',date(a.last_used)],['Policy version',page.policy_text],['Revocation generation',page.generation_text],['Record ID',page.serial_text]];
  if(item.withdrawal)rows.push(['Revoke locally',date(item.withdrawal.at)]);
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
    node.title=screenshot?'The current model will receive this screenshot when you send. Click to remove.':path;
    node.textContent=(screenshot?'Screenshot · Sent to model':path.split(/[\\/]/).pop())+'  ×';
    node.onclick=()=>{files=files.filter(p=>p!==path); listAttachments();};
    return node;
  }));
  layout();
}
function attach(list){
  if(dialogue||state!=='idle'||mode!=='studio'||!list.length)return;
  windowChannel.sendFiles({op:'files'},Array.from(list));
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
  }catch{show('Cannot paste this image. Save it and choose the file.',true);}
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
  input.placeholder = mode === 'app' ? 'Enter text · F2 to edit app' :
    dialogue ? (dialogue.page.plan?'Describe your changes':'Enter an answer') :
    state === 'busy' ? 'Add instructions · Enter to queue' : 'What would you like to build?';
  sizePrompt();
  refreshAction();
}
function refreshAction() {
  const recording = state === 'recording';
  const action = state !== 'idle' ? 'stop' : input.value.trim() ? 'send' : 'mic';
  $('window').dataset.state = action;
  const waiting = calls.length > 0 && action === 'send';
  $('action').disabled = input.disabled || waiting;
  $('action').title = waiting ? 'Input saved. Send when the app finishes.' : recording ? 'Stop dictation' : action === 'stop' ? 'Stop' : action === 'send' ? 'Send' : 'Voice input';
  $('action').setAttribute('aria-label', $('action').title);
  tellWorking();
}
// Only the host's local task-list reply carries rows. Never parse model text as controls.
function showResidents(rows) {
  const list=$('residentList');
  const operations={
    output:['View output','/job-output'],
    verify:['Check status','/check-job'],
    resume:['Resume','/resume-job','Send only the final status to the original model and resume the chat. Command output stays local.'],
    stop:['Stop','/stop-job','Request termination of this task and its child processes. Existing changes will remain.']
  };
  const active=()=>mode==='studio' && state==='idle' && !dialogue && !calls.length &&
    !$('result').hidden && !$('residentBoard').hidden;
  const button=(label,action)=>{
    const b=document.createElement('button');
    b.textContent=label;
    b.onclick=()=>{if(active() && list.contains(b))action();};
    return b;
  };
  $('contextMeter').hidden=true;
  $('heading').textContent=`Jobs · ${rows.length}`;
  $('report').hidden=true;
  $('residentBoard').hidden=$('refreshResidents').hidden=false;
  if(!rows.length)list.textContent='No jobs. While a command awaits confirmation, enter /job for handoff instructions.';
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
        const cancel=button('Cancel',()=>{prompt.remove();choose.focus();});
        const accept=button(`Confirm ${label}`,run);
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
function show(message, error = false, review = false, meter = '') {
  $('contextMeter').textContent = meter || '';
  $('contextMeter').hidden = !meter;
  $('residentBoard').hidden=$('refreshResidents').hidden=true;
  $('residentList').replaceChildren();
  $('report').hidden=false;
  state = 'idle';
  pane('result');
  $('result').classList.toggle('error', error);
  $('heading').textContent = error ? 'Pending' : mode === 'app' ? 'App' : 'X';
  $('report').textContent = message || 'Done';
  $('report').classList.toggle('code', mode === 'studio' && message.includes('main.x\n'));
  $('report').scrollTop = 0;
  $('review').hidden = !review;
  if(!review)$('listingDetails').hidden=true;
  $('copy').textContent = 'Copy';
  refresh();
  input.focus();
  raise();
}
let coveredResult = false;
function showPhase(text) {
  const phase = $('phase');
  if (phase.textContent === text) return;
  const follow = phase.scrollHeight - phase.scrollTop - phase.clientHeight < 3;
  phase.textContent = text;
  if (follow) phase.scrollTop = phase.scrollHeight;
  layout();
}
function progress(text) {
  // Several phases can replace one another before an empty timer check returns.
  if ($('activity').hidden) coveredResult = !$('result').hidden;
  pane('activity');
  showPhase(text);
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
  progress('Checking trial results');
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
    if($('askDraft').open && !stageDraft)$('askDraft').close('discard');
  }else unmountPage(true);
  if(r.failed && state==='idle' && $('setup').hidden && $('vault').hidden &&
     $('permissions').hidden && ($('result').hidden || $('review').hidden)){
    show('Could not open the preview. Check whether the app started before retrying.',true);
  }
}
function viewPacket({windowId,packet}){
  if(!separate || separate.id!==windowId || separate.closed || !mounted)return;
  if(Object.keys(packet||{}).length===1 && typeof packet.problem!=='string'){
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
  if(draft.open && !stageDraft){draft.onclose=null;draft.close('discard');}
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
  $('dialogueTitle').textContent=page.plan?'Approve plan':'Your input needed';
  $('dialogueBody').textContent=page.body;
  $('dialogueHint').textContent=page.plan?'Enter changes above or approve this plan.':
    page.choices.length?'Choose an option or enter your own answer above.':'Enter your answer above.';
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
  if(page.plan)add('Approve','approve');
  else page.choices.forEach((label,index)=>add(label,'choice',index));
  add('Cancel turn','cancel');
  state='idle';
  pane('dialogue');
  $('dialogue').scrollTop=0;
  refresh();
  input.focus();
  raise();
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
  topic=page.plan?'Plan':'Answer';
  state='busy';
  progress(action==='cancel'?'Canceling':'Resuming');
  send('submit',{app:false,input:'',files:[],dialogue:{serial:page.serial,action,index,text}});
}
// A draft of the program in its own window, or null. Its page is not this
// window's, so nothing that happens to a page here may answer it.
let stageDraft=null;
const laterDrafts=[];
function nextDraft(){
  layout();
  if(laterDrafts.length)renderSurface(laterDrafts.shift());
}
function draftGone(ticket){
  const at=laterDrafts.findIndex(r=>r.page.decision===ticket);
  if(at>=0)laterDrafts.splice(at,1);
  if(stageDraft!==ticket || !ticket)return;
  stageDraft=null;
  $('askDraft').onclose=nextDraft;
  $('askDraft').close('discard');
}
function renderSurface(r){
  if(r.page.copyClosed===true){
    unmountPage();
    state='idle';
    restoreQueue();
    show(r.text);
    return;
  }
  if(r.page.dialogue){showDialogue(r.page.dialogue);return;}
  if(r.page.askDraft===true){
    const source=r.page.request, own=r.page.stage===true;
    if($('askDraft').open){laterDrafts.push(r);return;}
    if(own)stageDraft=r.page.decision;
    else if(source ? !currentPage(source.document) || source.number!==calls[0]?.message.number : calls.length)return;
    if(!own && separate?.closed && calls.length){
      send('chooseDraft',{allow:false,ticket:r.page.decision,request:source});
      return;
    }
    if(!own && separate && calls.length)send('viewEditor',{windowId:separate.id});
    const box=$('askDraft');
    $('draftText').textContent=r.page.description;
    clearTimeout(watchdog);
    box.returnValue='discard';
    box.onclose=()=>{
      if(own)stageDraft=null;
      if(inspecting)watchdog=setTimeout(stop,35000);
      send('chooseDraft',{allow:box.returnValue==='approve',ticket:r.page.decision,request:source});
      nextDraft();
    };
    box.showModal();
    layout();
    raise();
    return;
  }
  if(r.page.vault){
    state='idle';pane('vault');refresh();
    $('vaultName').textContent=r.page.name;
    $('vaultDetail').textContent=r.page.detail;
    $('vaultValue').focus();
    raise();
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
    show('Cannot verify the preview window. Update X Desktop and its components together.',true);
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
      readout='Page trial timed out.';pendingPhoto=false;finishInspection();
    },35000);
    return;
  }
  state='idle';
  restoreQueue();
  calls=[];
  mounted=true;
  $('returnBase').hidden=!r.page.parallel;
  const title=r.page.look?.title||r.page.name;
  const back=r.page.noBase?'Close copy':'Original';
  $('returnBase').textContent=back;
  $('parallelBack').textContent=back;
  let heading=title;
  if(r.page.parallel){
    const version=r.page.copyLabel==='Recovery copy'?`Before upgrade ${r.page.parallel}`:`Version ${r.page.parallel}`;
    heading=(r.page.copyLabel||'Parallel')+' · '+version+' · '+title;
  }
  $('pageName').textContent=heading;
  $('pageName').title=`App info · ${r.text}`;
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
  $('appInfo').open=r.page.switched===true||r.page.notice===true;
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
  if(typeof e.data?.problem==='string' && Object.keys(e.data).length===1){
    // 试看和试用的报错随读数交回。这里只记用户正在用的页面。
    if(!inspecting && pageDocument)send('pageError',{document:pageDocument,text:e.data.problem.slice(0,500)});
    return;
  }
  if(!Number.isSafeInteger(id) || id<=lastId)return;
  lastId=id;
  if(Object.keys(e.data).length!==3 || typeof name!=='string' || !args || typeof args!=='object' || Array.isArray(args)){
    port.postMessage({id,error:'Provide a tool name and an argument object.'});
    return;
  }
  const unavailable=separate ? dialogue || separate.closed || !$('setup').hidden || !$('vault').hidden ||
    !$('permissions').hidden || (!$('result').hidden && !$('review').hidden) : $('surface').hidden;
  if((inspecting ? !!readout : state!=='idle') || unavailable || calls.length>=24){
    port.postMessage({id,error:'The app changed or another operation is running.'});
    return;
  }
  let payload;
  try {
    payload=JSON.stringify({name,args});
    const idLength=('"id":'+id+',').length;
    if(new TextEncoder().encode(payload).length+idLength>1048576)throw Error();
  } catch {
    port.postMessage({id,error:'Cannot encode the request or it exceeds 1 MiB.'});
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
  if(config?.companion && !separate && !(mounted && state==='idle' && mode==='studio')){send('tuck');return;}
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
    state = 'busy'; topic = 'Last app'; progress('Opening app'); send('resume');
  }
}

function menu() {
  if (dialogue || state !== 'idle') return;
  $('appSetup').hidden = mode !== 'app';
  $('commands').hidden = mode === 'app';
  $('openPermissions').hidden = !config?.permissionHistory;
  $('chooseFile').hidden=mode==='app';
  $('identity').textContent = mode === 'app' ? 'App' : 'X';
  $('toggle').hidden = !mounted && (config?.companion || !hasApp && !config?.last);
  $('toggle').textContent = mode === 'app' ? 'Edit app · F2' : (mounted || hasApp) ? 'App · F2' : 'Open last app';
  pane($('menu').hidden ? 'menu' : null);
}
let press;
$('mark').onpointerdown = e => {
  if (e.button !== 0 || !e.isPrimary) return;
  // Keep the caret and selection in the editor until this is a menu click.
  e.preventDefault();
  press = {id:e.pointerId, x:e.screenX, y:e.screenY};
  e.currentTarget.setPointerCapture(e.pointerId);
};
$('mark').onpointermove = e => {
  if (press?.id === e.pointerId && e.buttons === 1 && Math.hypot(e.screenX - press.x, e.screenY - press.y) > 3) {
    press = null;
    e.currentTarget.releasePointerCapture(e.pointerId);
    send('drag');
  }
};
$('mark').onpointerup = e => {
  if (press?.id !== e.pointerId) return;
  press = null;
  e.currentTarget.focus({preventScroll:true});
  menu();
};
$('mark').onpointercancel = $('mark').onlostpointercapture = e => {
  if (press?.id === e.pointerId) press = null;
};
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
  $('copy').textContent = ok ? 'Copied' : 'Press Ctrl+C';
  if (ok) selection.removeAllRanges();
};

const modelNames = 'model';
const modelCommand = new RegExp('^/(' + modelNames + ')(?=\\s|$)');
function submit(value) {
  if(dialogue || calls.length)return;
  const line = value.trim();
  if (!line || state !== 'idle') return;
  if(mode==='studio' && modelCommand.test(line)){
    const name=line.replace(modelCommand,'').trim();
    settings();
    if(!name)return;
    const matches=Object.entries(config.profiles).filter(([,models])=>models.includes(name));
    if(matches.length!==1){
      $('formError').textContent=matches.length?'Several providers offer this model. Choose one.':'Set up this model first.';
      return;
    }
    $('vendor').value=matches[0][0];
    vendorChanged();
    $('model').value=name;
    change('save',fields());
    return;
  }
  if (mode === 'studio' && line==='/permissions') {
    if(config?.permissionHistory)$('openPermissions').click();
    else show('Local permission history is unavailable in this installation.',true);
    return;
  }
  if (mode === 'studio' && ['/settings', '/settings'].includes(line)) { settings(); return; }
  state = 'busy';
  if (mode === 'studio' && line === config?.commands?.clock) {
    topic = 'Scheduled tasks';
    refreshAction();
    send('submit', {input:line, app:false});
    return;
  }
  topic = line.slice(0,70);
  progress(mode === 'app' ? 'App busy' : line === '/undo' ? 'Restoring previous version' : 'Reading project');
  const selected=mode==='studio' && !line.startsWith('/') ? files : [];
  send('submit', {app:mode === 'app', input:value,files:selected, ticket:line===config?.commands?.confirm?listingTicket:null});
  if(selected.length){files=[];listAttachments();}
}
function enter() {
  if (!input.value.trim() || composing) return;
  if (state === 'busy' && mode === 'studio' && !input.value.trim().startsWith('/')) {
    queued += (queued ? '\n' : '') + input.value;
    input.value = '';
    $('task').textContent = `Queued · ${queued}`;
  } else if (state === 'idle') {
    if (calls.length) return;
    if(dialogue){
      const line=input.value.trim();
      const action=line==='/cancel'?'cancel':dialogue.page.plan && line===config?.commands?.confirm?'approve':'text';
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
    restoreQueue(); send('stop'); progress('Stopping');
  } else if(dialogue)replyDialogue(dialogue,'cancel');
  else if(config?.companion && panes.every(id=>$(id).hidden))send('tuck');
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
      $('listening').textContent=seconds && seconds<=Math.min(3,config.pause-1) ? `Stop in ${seconds}s` : 'Listening';
      return;
    }
    const seconds=Math.floor(r.ms/1000), bars=$('wave').children;
    $('elapsed').textContent=Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0');
    for(let i=0;i<bars.length;i++) bars[i].style.height=bars[i+1]?.style.height || (4+24*r.volume)+'px';
  },
  finish(token) {
    state='dictating';send('finish',{token});progress('Recognizing speech');
  },
  append(text,capped) {
    input.value+=text;
    state='idle';refresh();collapse();
    if(capped)show('Recording limit reached. Review the text before sending.');
  },
  countdown(seconds) {
    pane('pending');$('countdown').textContent=`Send in ${seconds}s · Esc to keep`;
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
    topic = vendor(config.voice.selected)?.name || 'Windows dictation';
    state='recording'; pane(); refresh();
    $('listening').textContent = 'Listening';
    $('elapsed').textContent = '0:00';
    turn.start();
  }
};


windowChannel.receive( ({data:r}) => {
  switch (r.event) {
    case 'language':
      $('languageRow').hidden = !r.enabled;
      $('language').disabled = false;
      $('language').value = r.language;
      $('languageHint').textContent = r.failed ? 'Could not save the language. Try again.' : 'Restart the IDE to apply.';
      break;
    case 'writeReceipt': {
      const at=new Date().toLocaleString('en',{hour12:false});
      receipts.unshift(at+' · '+(r.confirmed?'Written':'Pending verification')+'\n'+r.path+'\n'+r.detail);
      receipts.length=Math.min(receipts.length,20);
      $('writeReceipts').textContent=receipts.join('\n\n');
      $('writeHistory').hidden=false;
      break;
    }
    case 'permissions': renderPermission(r); break;
    case 'files':
      if(dialogue)break;
      if(!r.paths.length){show('Cannot read the path. Choose a file on disk.',true);break;}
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
      if(r.companion){
        for(const id of ['minimize','close']){$(id).title='Collapse · F2';$(id).setAttribute('aria-label','Collapse');}
      }
      const kinds = $('permissionKind'), selected = kinds.value;
      kinds.replaceChildren(...r.permissionCategories.map(item => new Option(item.title, item.kind)));
      if (selected) kinds.value = selected;
      refresh();
      if (r.damaged && !changed) show('Model settings are damaged. Opened offline. Review Model settings in the X menu before restoring.',true);
      if (changed) {
        lockSettings(false);
        if (!$('setup').hidden) {
          settings(speech);
          const notice = r.savedBackup ? `Settings reset. Backup at ${r.savedBackup}` : 'Settings saved.';
          $('feedback').textContent = notice + (r.syncWarning ? ' Directory sync unconfirmed.' : '');
        }
      }
      break;
    }
    case 'rebuilt':
      $('feedback').textContent = `Settings reset. Backup at ${r.path}`;
      break;
    case 'probe': probed(r); break;
    case 'level': case 'transcribing': case 'dictated': case 'dictation':
      turn.receive(r); break;
    case 'phase':
      if(topic==='Scheduled tasks' && state==='busy')progress(r.text);
      else showPhase(r.text);
      break;
    case 'viewPacket': viewPacket(r);break;
    case 'viewClosed': viewClosed(r);break;
    case 'captured': if(inspecting==='look' && currentPage(r.document) && pendingPhoto && r.ticket===pendingPhoto)finishInspection(r.data); break;
    case 'unmount':
      unmountPage();
      break;
    case 'screen': renderSurface(r); break;
    case 'draftGone': draftGone(r.ticket); break;
    case 'stage':
      // The program opened in its own window. Nothing here shows its page.
      unmountPage();
      state='idle';
      restoreQueue();
      if(r.notice)show(r.text);
      else {pane();refresh();}
      break;
    case 'stageClosed':
      // Never cover work, a question or a form. The program's window tells too.
      if(state==='idle' && !dialogue && ['setup','vault','permissions','surface'].every(id=>$(id).hidden) &&
         ($('result').hidden || $('review').hidden))show(r.text,true);
      else raise();
      break;
    case 'answer':
      listingTicket=r.listing?.ticket??null;
      treeReview=false;
      $('treeCheck').hidden=true;
      $('rememberListing').disabled=false;
      treeChoice=r.listing?.tree?{...r.listing.tree,request:r.text}:null;
      $('reviewTree').hidden=!treeChoice;
      $('rememberListing').textContent='Allow 7 days';
      $('rememberListing').hidden=!listingTicket;
      const approval = r.resident ? config?.commands?.resident : config?.commands?.confirm;
      $('approveAction').disabled = !approval;
      $('approveAction').dataset.text = approval || '';
      $('approveAction').textContent = r.resident ? 'Keep running' : listingTicket ? 'Just once' : 'Confirm';
      $('listingDetails').hidden=!listingTicket;
      $('listingDetails').open=false;
      $('listingFacts').textContent=listingTicket ? JSON.stringify(r.listing.page,null,2) : '';
      if(listingTicket && r.listing.connector){
        const {details:d,stage,page,declaration,prompt}=r.listing.page;
        const inspect=stage==='inspect';
        $('permissionKind').value=prompt.kind;
        $('rememberListing').textContent=inspect?prompt.title:prompt.label;
        const summary=d.app+' · '+d.server+' / '+d.tool+'\n'+d.command+`\nLaunch arguments ${JSON.stringify(d.argv)}\nTool arguments ${JSON.stringify(d.args)}\nSend results to ${d.model} at ${d.address}`;
        const notice=prompt.policy;
        const policy=inspect?'“Check tool” starts the service to read its declaration without calling the tool.':(`The service claims read-only, non-destructive access with no external calls. Verify these claims independently.\nApproval permits repeated launches and calls with the same tool and arguments until ${new Date(page.offer.expires).toLocaleString('en',{hour12:false})}. Stopping revokes access.`);
        show(summary+'\n\n'+notice+'\n'+policy+'\n“Just once” runs the tool without saving your decision.\nProgram SHA-256 '+d.image+(declaration?'\nDeclaration SHA-256 '+declaration:''),false,true);
      }else if(listingTicket){
        const {page,prompt,native}=r.listing;
        $('permissionKind').value=prompt.kind;
        $('rememberListing').textContent=prompt.label;
        let extra='',suffix='';
        if(native){
          const details=JSON.parse(page.offer.evidence.binding.scope.limits)[1];
          extra=(native.command?'\n'+native.command:'')+'\nArguments '+JSON.stringify(native.args)+'\nProgram SHA-256 '+details[5];
          suffix='\n\n“Just once” uses standard confirmation.\n'+r.text;
        }else if(prompt.kind==='create'||prompt.kind==='write'){
          suffix='\n\nThis request\n'+r.text.split('\n').slice(2,-1).join('\n');
        }
        show(approvalText(page,prompt,extra)+suffix,false,true);
      }else{
        show(r.text, false, r.review, r.meter);
        if(Array.isArray(r.residentRows) && !r.review)showResidents(r.residentRows);
      }
      if (queued && $('review').hidden) { const next=queued; queued=''; submit(next); }
      else { restoreQueue(); refresh(); }
      break;
    case 'app':
      unmountPage();restoreQueue(); hasApp=true; config.last=true; modeTo('app');
      if (r.warning) show(r.warning);
      break;
    case 'stopped': {
      const reopen = mode === 'studio' ? '\nTo resume the project, enter /open project_name.' : '';
      unmountPage();
      hasApp=r.app;
      if (!hasApp) modeTo('studio');
      show('Stopped. Written changes remain and sent requests may still be running.' + reopen);
      break;
    }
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
  if(!dialogue && config?.selected && config.commands?.clock && state==='idle' && mode==='studio' && !calls.length && !input.value &&
      !composing && !turn.pending() && ($('result').hidden || !$('residentList').querySelector('.residentDecision')) &&
      $('surface').hidden && $('menu').hidden && $('setup').hidden &&
      $('permissions').hidden && $('vault').hidden && $('review').hidden && $('activity').hidden) submit(config.commands.clock);
},30000);
