'use strict';
// This document has an opaque origin. All calls go through the parent.
(() => {
  let sequence = 0;
  const pending = new Map();
  window.x = Object.freeze({
    call(name, args = {}) {
      return new Promise((resolve, reject) => {
        const id = ++sequence;
        pending.set(id, {resolve, reject});
        parent.postMessage({id,name,args}, 'https://studio.x');
      });
    }
  });
  addEventListener('message', event => {
    if (event.source !== parent || event.origin !== 'https://studio.x') return;
    const {id,ok,error} = event.data || {};
    const call = pending.get(id);
    if (!call) return;
    pending.delete(id);
    if (error) call.reject(new Error(error));
    else call.resolve(ok);
  });
  addEventListener('keydown', event => {
    if (event.key === 'F2') parent.postMessage({toggle:true}, 'https://studio.x');
  });
})();

(() => {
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
  addEventListener('message', async event=>{
    if(event.source!==parent || event.origin!=='https://studio.x'||!event.data?.check)return;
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
    parent.postMessage({observation:JSON.stringify({text:ui.text(),result,errors})},'https://studio.x');
  });
})();
