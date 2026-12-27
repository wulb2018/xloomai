'use strict';
// The current top-level shell owns this channel. Never pass it to a child.
const windowChannel = (() => {
  const native = window.chrome.webview;
  return Object.freeze({
    send(packet) { native.postMessage(packet); },
    sendFiles(packet, files) { native.postMessageWithAdditionalObjects(packet, files); },
    receive(listener) { native.addEventListener('message', listener); }
  });
})();
