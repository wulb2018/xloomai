'use strict';
// This shell receives no editor state, secrets, paths or host commands.
(() => {
  const host=window.chrome.webview, frame=document.querySelector('iframe');
  let port;
  function close(){host.postMessage({close:true});}
  function focusEditor(){host.postMessage({toggle:true});}
  host.addEventListener('message',e=>port?.postMessage(e.data));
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
      if(!Number.isSafeInteger(data?.id) || data.id<1)return;
      try {
        const body=JSON.stringify(data);
        if(new TextEncoder().encode(body).length>1048576)throw Error();
        host.postMessage(JSON.parse(body));
      }catch{
        port.postMessage({id:data.id,error:'应用请求无法编码或超过 1 MiB。'});
      }
    };
    host.postMessage({ready:true});
  });
  frame.src='https://page.x/';
})();
