'use strict';
// This document has an opaque origin. All calls go through the parent.
(() => {
  const {port1:port,port2}=new MessageChannel();
  // Every parent is fixed by the response's frame-ancestors policy. The external
  // preview and the delivered program's own window have their own origins and
  // cannot load the editor's scripts.
  const parentOrigin = location.ancestorOrigins[0];
  if(!['https://studio.x','https://preview.x','https://app.x'].includes(parentOrigin))return;
  parent.postMessage({attach:true},parentOrigin,[port2]);
  let sequence = 0;
  const pending = new Map();
  window.x = Object.freeze({
    call(name, args = {}) {
      return new Promise((resolve, reject) => {
        const id = ++sequence;
        pending.set(id, {resolve, reject});
        try {
          const packet = JSON.stringify({id,name,args});
          if(new TextEncoder().encode(packet).length>1048576)throw Error('App request too large.');
          port.postMessage(JSON.parse(packet));
        } catch(e) {
          pending.delete(id);
          reject(e);
        }
      });
    }
  });
  port.addEventListener('message', event => {
    const {id,ok,error} = event.data || {};
    const call = pending.get(id);
    if (!call) return;
    pending.delete(id);
    if (error) call.reject(new Error(error));
    else call.resolve(ok);
  });
  port.start();
  addEventListener('keydown', event => {
    if (event.isTrusted && !event.isComposing && event.key === 'F2') port.postMessage({toggle:true});
  });

  // 试看和试用时随读数交回，平时用着的界面则留给下一次对话。
  const errors = [], notes = [], told = new Set();
  function tell(list, what) {
    const text = String(what).slice(0,500);
    if(told.size>=30 || told.has(text))return;
    told.add(text);
    list.push(text);
    port.postMessage({problem:text});
  }
  addEventListener('error', e=>{
    const file=(e.filename || '').split('/').pop();
    if(e.message)tell(errors, e.message+(file ? '('+file+':'+e.lineno+')' : ''));
    else if(e.target && e.target!==window)tell(errors, `Cannot read ${e.target.src || e.target.href || 'a file'}`);
  }, true);
  addEventListener('unhandledrejection', e=>tell(errors, (e.reason && e.reason.message) || e.reason));
  addEventListener('securitypolicyviolation', e=>tell(errors, e.blockedURI==='inline' ?
    'Inline scripts cannot run. Put them in a JS file in ui/.' : `The page cannot access ${e.blockedURI}`));
  const log = console.error;
  console.error = (...all)=>{tell(notes, all.map(String).join(' '));log.apply(console,all);};
  const wait = ms=>new Promise(resolve=>setTimeout(resolve,ms));
  function element(hint) {
    let node;
    try { node=document.querySelector(hint); } catch {}
    node ||= [...document.querySelectorAll('button,input,textarea,a,label,[role=button]')].find(
      e=>e.placeholder===hint || e.textContent.trim()===hint || e.getAttribute('aria-label')===hint);
    if(!node)throw Error(`Page is missing ${hint}`);
    node.focus();
    return node;
  }
  const ui = Object.freeze({
    wait,
    text:()=>document.body.innerText.slice(0,12000),
    async type(hint,value) {
      const node=element(hint);
      node.value=value;
      for(const event of ['input','change'])node.dispatchEvent(new Event(event,{bubbles:true}));
      await wait(60);
    },
    async click(hint){element(hint).click();await wait(250);},
    async key(key){
      const node=document.activeElement;
      const allowed=node.dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true,cancelable:true}));
      if(allowed && key==='Enter' && node.form) node.form.requestSubmit();
      node.dispatchEvent(new KeyboardEvent('keyup',{key,bubbles:true}));
      await wait(200);
    }
  });
  port.addEventListener('message', async event=>{
    if(!event.data?.check)return;
    if(document.readyState!=='complete')await new Promise(resolve=>addEventListener('load',resolve,{once:true}));
    if(event.data.dark)document.documentElement.style.colorScheme='dark';
    let result;
    try{
      if(event.data.check==='try_ui'){
        await new Promise((resolve,reject)=>{
          const script=document.createElement('script');
          script.crossOrigin='anonymous';
          script.src='/__exercise.js';
          script.onload=resolve;script.onerror=()=>reject(Error('Cannot load the trial script'));
          document.head.append(script);
        });
        result=await window.__exercise(ui);
      }
      await wait(300);
    } catch(e){tell(errors,e);}
    port.postMessage({observation:JSON.stringify({text:ui.text(),result,errors,...(notes.length ? {console:notes} : {})})});
  });
})();
