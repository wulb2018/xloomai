'use strict';
// This shell receives no editor state, secrets, paths or host commands.
(() => {
  const frame=document.querySelector('iframe');
  let port;
  function close(){windowChannel.send({close:true});}
  function focusEditor(){windowChannel.send({toggle:true});}
  windowChannel.receive(e=>port?.postMessage(e.data));
  window.addEventListener('keydown',e=>{
    if(e.isTrusted && e.key==='F2' && !e.isComposing){e.preventDefault();focusEditor();}
  });
  window.addEventListener('message',e=>{
    if(e.source!==frame.contentWindow || e.origin!=='null' ||
       e.data?.attach!==true || e.ports.length!==1)return;
    if(port){e.ports[0].close();port.close();close();return;}
    port=e.ports[0];
    port.onmessage=({data})=>{
      if(data?.toggle===true && Object.keys(data).length===1){focusEditor();return;}
      if(typeof data?.problem==='string' && Object.keys(data).length===1){
        windowChannel.send({problem:data.problem.slice(0,500)});
        return;
      }
      if(!Number.isSafeInteger(data?.id) || data.id<1)return;
      try {
        const body=JSON.stringify(data);
        if(new TextEncoder().encode(body).length>1048576)throw Error();
        windowChannel.send(JSON.parse(body));
      }catch{
        port.postMessage({id:data.id,error:'Cannot encode the request or it exceeds 1 MiB.'});
      }
    };
    windowChannel.send({ready:true});
  });
  frame.src='https://page.x/';
})();
