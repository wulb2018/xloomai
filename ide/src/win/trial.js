// 智能体试用界面时用的几个动作。像人一样按看得见的文字找东西。
(() => {
  const seen = (e) => {
    const r = e.getBoundingClientRect();
    const s = getComputedStyle(e);
    return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none";
  };
  const words = (e) =>
    [e.innerText, e.value, e.placeholder, e.title, e.getAttribute("aria-label"), e.labels?.[0]?.innerText]
      .filter(Boolean)
      .map((t) => t.trim());
  const find = (what, list) => {
    try {
      const e = document.querySelector(what);
      if (e) return e;
    } catch {}
    const all = [...document.querySelectorAll(list)].filter(seen);
    const hit = (same) => all.filter((e) => words(e).some((t) => same(t))).pop();
    const e = hit((t) => t === what) || hit((t) => t.includes(what));
    if (!e) throw new Error(`界面上没有找到“${what}”`);
    return e;
  };
  const fire = (e, ...names) => names.forEach((n) => e.dispatchEvent(new Event(n, { bubbles: true })));
  const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
  window.ui = {
    wait,
    text: () => document.body.innerText,
    async click(what) {
      const e = find(what, "button,a,label,summary,input,select,[role],[onclick],li,td,span,div");
      if (e.disabled) throw new Error(`“${what}”现在按不了`);
      e.scrollIntoView({ block: "nearest" });
      e.click();
      await wait(250);
    },
    async type(what, text) {
      const e = find(what, "input,textarea,select,[contenteditable]");
      e.focus();
      if (e.isContentEditable) e.textContent = text;
      else {
        const kind = Object.getPrototypeOf(e);
        Object.getOwnPropertyDescriptor(kind, "value").set.call(e, String(text));
      }
      fire(e, "input", "change");
      await wait(50);
    },
    async key(name) {
      const e = document.activeElement || document.body;
      for (const n of ["keydown", "keyup"])
        e.dispatchEvent(new KeyboardEvent(n, { key: name, bubbles: true, cancelable: true }));
      if (name === "Enter" && e.form) e.form.requestSubmit();
      await wait(250);
    },
  };
})();
