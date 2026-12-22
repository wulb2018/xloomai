// 每个应用的页面最先运行这一段：给界面一个 `x.call`，再把脚本错误报出来。
(() => {
  const port = window.chrome.webview;
  const waiting = new Map();
  let next = 1;
  port.addEventListener("message", (e) => {
    const m = e.data;
    if (m.event) return void window.dispatchEvent(new CustomEvent("x:" + m.event, { detail: m }));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    "error" in m ? w.no(new Error(m.error)) : w.yes(m.ok);
  });
  const x = {
    // 调用 X 里的一个工具。成功得到它的返回值，失败抛出错误，错误的文字可以直接给用户看。
    call(tool, args = {}) {
      return new Promise((yes, no) => {
        const id = next++;
        waiting.set(id, { yes, no });
        port.postMessage({ id, tool, args });
      });
    },
  };
  Object.defineProperty(window, "x", { value: Object.freeze(x) });
  const report = (what) => port.postMessage({ problem: String(what).slice(0, 2000) });
  addEventListener(
    "error",
    (e) => {
      if (e.message) report(`${e.message}（${(e.filename || "").split("/").pop()}:${e.lineno}）`);
      else if (e.target && e.target !== window) report(`读不到 ${e.target.src || e.target.href || "一个文件"}`);
    },
    true,
  );
  addEventListener("unhandledrejection", (e) => report((e.reason && e.reason.message) || e.reason));
  addEventListener("securitypolicyviolation", (e) => report(`界面不能访问 ${e.blockedURI}`));
  const log = console.error;
  console.error = (...all) => (report(all.map(String).join(" ")), log.apply(console, all));
})();
