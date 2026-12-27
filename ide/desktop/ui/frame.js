'use strict';
// This document has an opaque origin. All calls go through the parent.
(() => {
  const {port1:port,port2}=new MessageChannel();
  // Both parents are fixed by the response's frame-ancestors policy. The
  // external preview has its own origin and cannot load the editor's scripts.
  const parentOrigin = location.ancestorOrigins[0];
  if(!['https://studio.x','https://preview.x'].includes(parentOrigin))return;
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
          if(new TextEncoder().encode(packet).length>1048576)throw Error('应用请求过大。');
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

  const errors = [];
  addEventListener('error', e=>errors.push(e.message || '资源加载失败'));
  addEventListener('unhandledrejection', e=>errors.push(String(e.reason)));
  const wait = ms=>new Promise(resolve=>setTimeout(resolve,ms));
  function element(hint) {
    let node;
    try { node=document.querySelector(hint); } catch {}
    node ||= [...document.querySelectorAll('button,input,textarea,a,label,[role=button]')].find(
      e=>e.placeholder===hint || e.textContent.trim()===hint || e.getAttribute('aria-label')===hint);
    if(!node)throw Error('页面没有 '+hint);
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
          script.src='/__exercise.js';
          script.onload=resolve;script.onerror=()=>reject(Error('无法载入试用脚本'));
          document.head.append(script);
        });
        result=await window.__exercise(ui);
      }
      await wait(300);
    } catch(e){errors.push(String(e));}
    port.postMessage({observation:JSON.stringify({text:ui.text(),result,errors})});
  });
})();
