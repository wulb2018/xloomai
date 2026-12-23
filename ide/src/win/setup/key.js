// 软件或者外面的工具要用的一个 key，请用户填。
const $ = (id) => document.getElementById(id);
const close = () => chrome.webview.postMessage({ close: true });

fetch("ask.json")
  .then((r) => r.json())
  .then((ask) => {
    for (const k of ["name", "to", "why"]) $(k).textContent = ask[k].replace(/[。.]$/, "");
  });

$("form").onsubmit = async (e) => {
  e.preventDefault();
  const button = $("form").querySelector(".main");
  button.disabled = true;
  try {
    // 存好以后，窗口由外面关掉。
    await x.call("key", { key: $("key").value });
    $("key").value = "";
  } catch (why) {
    $("bad").textContent = why.message;
    button.disabled = false;
    $("key").focus();
  }
};
$("no").onclick = close;
addEventListener("keydown", (e) => e.key === "Escape" && !e.isComposing && close());
// 右键只用来粘贴，别的地方不弹出浏览器的菜单。
addEventListener("contextmenu", (e) => e.target.matches("input") || e.preventDefault());
$("key").focus();
