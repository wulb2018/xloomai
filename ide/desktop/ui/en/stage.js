'use strict';
// The program's own window. Its page may only call the program's own tools.
// The line at the bottom belongs to this shell, so no page can hide or fake it.
(() => {
  const state=document.getElementById('state'), talk=document.getElementById('talk');
  let frame=document.querySelector('iframe'), port=null, generation=0, serial=0;
  const waiting=new Map();
  const toggle=()=>windowChannel.send({op:'toggle'});
  function clear(){
    port?.close();
    port=null;
    waiting.clear();
    // Late messages of the previous document cannot pass the source check.
    const fresh=frame.cloneNode(false);
    fresh.removeAttribute('src');
    fresh.hidden=true;
    frame.replaceWith(fresh);
    frame=fresh;
  }
  function receive({data,ports}){
    if(data?.toggle===true && Object.keys(data).length===1){toggle();return;}
    if(typeof data?.problem==='string' && Object.keys(data).length===1){
      windowChannel.send({op:'error',generation,text:data.problem.slice(0,500)});
      return;
    }
    const id=data?.id;
    if(ports.length || !Number.isSafeInteger(id) || id<1)return;
    const {name,args}=data;
    if(Object.keys(data).length!==3 || typeof name!=='string' || !args || typeof args!=='object' || Array.isArray(args)){
      port.postMessage({id,error:'Provide a tool name and an argument object.'});
      return;
    }
    let payload;
    try{
      payload=JSON.stringify({name,args});
      if(new TextEncoder().encode(payload).length>1048576)throw Error();
    }catch{
      port.postMessage({id,error:'Cannot encode the request or it exceeds 1 MiB.'});
      return;
    }
    waiting.set(++serial,id);
    windowChannel.send({op:'call',generation,number:serial,payload});
  }
  windowChannel.receive(({data:r})=>{
    if(r.event==='open'){
      clear();
      generation=r.generation;
      state.hidden=true;
      frame.hidden=false;
      frame.src='https://page.x/';
    }else if(r.event==='state'){
      clear();
      generation=0;
      state.textContent=r.text;
      state.hidden=false;
    }else if(r.event==='reply'){
      const id=waiting.get(r.reply.id);
      if(r.generation!==generation || id===undefined)return;
      waiting.delete(r.reply.id);
      port.postMessage({...r.reply,id});
    }else if(r.event==='working'){
      talk.textContent=r.on ? 'Editing · View progress' : 'What would you change? Speak here';
    }else if(r.event==='focus'){
      if(!frame.hidden)frame.focus();
    }
  });
  window.addEventListener('message',e=>{
    if(!generation || e.source!==frame.contentWindow || e.origin!=='null' ||
       e.data?.attach!==true || e.ports.length!==1)return;
    // The document loaded itself again. Its earlier calls have no reader left.
    port?.close();
    waiting.clear();
    const own=port=e.ports[0];
    own.onmessage=event=>{if(port===own)receive(event);};
    if(document.hasFocus())frame.focus();
  });
  talk.onclick=toggle;
  window.addEventListener('keydown',e=>{
    if(e.isTrusted && e.key==='F2' && !e.isComposing){e.preventDefault();toggle();}
  });
  windowChannel.send({op:'ready'});
})();
