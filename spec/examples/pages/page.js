"use strict";
const note = document.querySelector("#note");
const result = document.querySelector("#result");
const send = document.querySelector("#send");
const pick = document.querySelector("#pick");
const cancel = document.querySelector("#cancel");
const bridge = window.xloom;
let composing = false;
let index = 0;
let pending = null;

function fit() {
    note.style.height = "auto";
    note.style.height = (note.scrollHeight + note.offsetHeight - note.clientHeight) + "px";
}
function state(request) {
    pending = request;
    send.disabled = pick.disabled = request !== null;
    cancel.hidden = !request;
}
function request(action) {
    if (pending || composing || !bridge) return;
    const payload = action === "submit" ? note.value : "";
    if (action === "submit" && (!payload.trim() || new TextEncoder().encode(payload).length > 65536)) {
        result.textContent = "请输入 1 至 65536 字节的有效文字";
        return;
    }
    const packet = {version: 1, document: bridge.document, number: ++index, action, payload, cancel: false};
    state(packet);
    result.textContent = "处理中…";
    try {
        bridge.send(packet);
    } catch {
        state(null);
        result.textContent = "请求未确认";
    }
}
note.addEventListener("input", fit);
window.addEventListener("resize", fit);
note.addEventListener("compositionstart", () => { composing = true; });
note.addEventListener("compositionend", () => { composing = false; });
note.addEventListener("keydown", e => {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing || composing || e.keyCode === 229) return;
    e.preventDefault();
    if (!e.repeat && !send.disabled) request("submit");
});
send.onclick = () => request("submit");
pick.onclick = () => request("pick");
cancel.onclick = () => {
    if (!pending) return;
    const packet = pending;
    state(null);
    result.textContent = "已停止等待";
    try {
        bridge.send({...packet, action: "cancel", payload: "", cancel: true});
    } catch {
        result.textContent = "取消未确认";
    }
};
if (bridge) {
    bridge.receive(reply => {
        if (!pending || reply?.number !== pending.number || reply.document?.id !== pending.document.id ||
            reply.document.generation !== pending.document.generation || typeof reply.text !== "string") return;
        state(null);
        result.textContent = reply.text;
    });
    result.textContent = "内容只在当前窗口显示";
    state(null);
}
fit();
