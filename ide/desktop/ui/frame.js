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
