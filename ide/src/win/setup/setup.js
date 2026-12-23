// 设置的窗口。要做的事都在外面（src/setup.rs），这里只显示和收集。
const main = document.getElementById("main");
/** 外面给的全部内容：vendors、model、voice、presets、file。 */
let all;
/** 每一家有哪些模型，问过一次就记着。 */
const lists = new Map();
let back = () => chrome.webview.postMessage({ close: true });

const el = (tag, set = {}, ...inside) => {
  const e = Object.assign(document.createElement(tag), set);
  for (const [k, v] of Object.entries(set)) if (k.startsWith("aria-")) e.setAttribute(k, v);
  e.append(...inside.flat().filter((i) => i !== null && i !== undefined && i !== false));
  return e;
};
const button = (text, onclick, className = "") => el("button", { type: "button", onclick, className }, text);
const note = (kind) => el("p", { className: kind, role: kind === "bad" ? "alert" : "status" });
const show = (goBack, ...inside) => {
  back = goBack;
  main.replaceChildren(...inside.flat().filter(Boolean));
  scrollTo(0, 0);
};

/** 做一件事，做的时候按钮不能再按，出错写在 bad 里。做成了返回真。 */
const act = async (who, bad, work) => {
  who.disabled = true;
  bad.textContent = "";
  try {
    await work();
    return true;
  } catch (e) {
    bad.textContent = e.message;
    return false;
  } finally {
    who.disabled = false;
  }
};

const preset = (v) => all.presets.find((p) => p.id === v.from);
const hears = (v) => v.kind === "openai" && (preset(v)?.voice ?? true);
const current = (voice) => all[voice ? "voice" : "model"];

// ---- 主页 ----

function home() {
  if (!all.vendors.length) return choose();
  show(
    () => chrome.webview.postMessage({ close: true }),
    el("h2", { style: "margin-top:0" }, "正在使用"),
    el("div", { className: "card" }, using(false), using(true)),
    el("h2", {}, "厂商"),
    all.vendors.map(card),
    button("＋ 加一家厂商", choose, "wide"),
    el("p", { className: "faint", style: "margin-top:16px" },
      `key 存在系统的凭据管理器里，只会发给它自己的那家厂商。别的设置在 ${all.file}，里面没有 key。`),
  );
}

function using(voice) {
  const now = current(voice);
  const said = note("good");
  const bad = note("bad");
  const groups = all.vendors
    .map((v) => [v, voice ? v.voices : v.models])
    .filter(([, models]) => models.length)
    .map(([v, models]) =>
      el("optgroup", { label: v.name }, models.map((m) =>
        el("option", { value: JSON.stringify([v.id, m]), selected: now?.vendor === v.id && now.model === m }, m))));
  const label = voice ? "语音识别" : "大模型";
  const hint = voice
    ? "还没有。在下面带“语音”的那一家里加一个，就能用麦克风说话"
    : "还没有。在下面加一个";
  if (!groups.length) {
    return el("div", { className: "row" }, el("span", { className: "what" }, label), el("span", { className: "faint grow" }, hint));
  }
  const select = el("select", { "aria-label": label }, now ? null : el("option", { value: "", selected: true }, "选一个"), groups);
  select.onchange = () => {
    if (!select.value) return;
    const [id, model] = JSON.parse(select.value);
    act(select, bad, async () => {
      all = await x.call("use", { id, model, voice });
      home();
    });
  };
  const go = button("试一下", () => {
    said.textContent = "正在问…";
    act(go, bad, async () => (said.textContent = await x.call("try", { voice }))).then((ok) => ok || (said.textContent = ""));
  });
  go.disabled = !now;
  return el("div", { style: voice ? "margin-top:8px" : "" },
    el("div", { className: "row" }, el("span", { className: "what" }, label), select, go), said, bad,
    voice || all.vendors.flatMap((v) => v.models).length < 2 ? null
      : el("p", { className: "faint" }, "换大模型以后，从头开始一个新的对话。做过的软件和提过的要求都还记得。"));
}

function card(v) {
  const bad = note("bad");
  const chips = (voice) => {
    const now = current(voice);
    const one = (model) => {
      const on = now?.vendor === v.id && now.model === model;
      const use = button(on ? `${model}　在用` : model, () => act(use, bad, async () => {
        all = await x.call("use", { id: v.id, model, voice });
        home();
      }));
      use.title = on ? "正在用" : "点一下就用它";
      const drop = button("×", () => act(drop, bad, async () => {
        all = await x.call("model", { id: v.id, model, voice, on: false });
        home();
      }));
      drop.setAttribute("aria-label", `去掉 ${model}`);
      return el("span", { className: on ? "chip now" : "chip" }, use, drop);
    };
    return el("div", { className: "row" },
      el("span", { className: "what" }, voice ? "语音识别" : "大模型"),
      el("div", { className: "row grow" }, (voice ? v.voices : v.models).map(one), button("＋ 加", () => models(v.id, voice), "plain")));
  };
  const box = el("div", { className: "card" },
    el("div", { className: "row" },
      el("b", {}, v.name), el("span", { className: "faint grow host" }, v.host),
      button("改", () => form(v), "plain"), button("删掉", sure, "plain")),
    v.ready ? null : el("div", { className: "row" }, el("span", { className: "bad grow" }, v.why), button("填 key", () => form(v))),
    chips(false), hears(v) || v.voices.length ? chips(true) : null, bad);
  function sure() {
    const yes = button("删掉", () => act(yes, bad, async () => {
      all = await x.call("forget", { id: v.id });
      lists.delete(v.id);
      home();
    }));
    const text = v.key ? `删掉 ${v.name}？它的 key 也会从这台电脑上删掉。` : `删掉 ${v.name}？`;
    box.replaceChildren(el("div", { className: "row" }, el("span", { className: "grow" }, text), yes, button("不删", home)), bad);
  }
  return box;
}

// ---- 加一家，改一家 ----

function choose() {
  const first = !all.vendors.length;
  const one = (p) => el("button", { type: "button", onclick: () => form(null, p) },
    el("b", {}, p.name), p.voice ? el("span", { className: "tag" }, "有语音") : null, el("small", {}, p.about));
  show(first ? () => chrome.webview.postMessage({ close: true }) : home,
    el("h1", {}, first ? "先选一家，大模型由它提供" : "加哪一家？"),
    el("p", { className: "faint" }, "要先在这家的网站上注册，拿到一个 key。可以加好几家，随时换着用。想用麦克风说话，要有一家带“有语音”的。"),
    el("div", { className: "grid", style: "margin-top:12px" }, all.presets.map(one),
      el("button", { type: "button", onclick: () => form(null, null) }, el("b", {}, "别的厂商"), el("small", {}, "自己填地址"))),
    first ? null : el("div", { className: "row end" }, button("返回", home)));
}

/** old 是要改的那一家，新加的写空；p 是现成的厂商，自己填地址的写空。 */
function form(old, p = old && preset(old)) {
  const bad = note("bad");
  const start = old ?? p ?? { name: "", url: "https://", kind: "openai" };
  const local = p?.id === "ollama";
  const field = (name, text, set = {}) => {
    const input = el("input", { id: name, value: start[name] ?? "", autocomplete: "off", spellcheck: false, ...set });
    return [el("label", { htmlFor: name }, text), input];
  };
  const key = el("input", { id: "key", type: "password", autocomplete: "off", spellcheck: false,
    placeholder: old?.key && old.ready ? "已经存好了，不换就空着" : "粘贴在这里" });
  const look = button("看看", () => {
    key.type = key.type === "password" ? "text" : "password";
    look.textContent = key.type === "password" ? "看看" : "藏起来";
  });
  const place = [field("name", "名字", { placeholder: "随便起，自己认得就行" }), field("url", "地址", { inputMode: "url" })];
  const kind = el("select", { id: "kind" },
    el("option", { value: "openai", selected: start.kind === "openai" }, "OpenAI 兼容（多数厂商是这种）"),
    el("option", { value: "anthropic", selected: start.kind === "anthropic" }, "Claude 兼容"));
  const deep = el("select", { id: "effort" },
    [["low", "少想一点，又快又省"], ["medium", "平常"], ["high", "多想一点"], ["xhigh", "想很久"], ["max", "想到底，最慢最贵"]]
      .map(([value, text]) => el("option", { value, selected: value === (start.effort ?? "medium") }, text)));
  const save = el("button", { className: "main" }, "保存");
  const send = async () => {
    const claude = kind.value === "anthropic";
    const got = await x.call("save", {
      id: old?.id ?? "", from: p?.id ?? null, kind: kind.value, effort: claude ? deep.value : null,
      name: document.getElementById("name").value, url: document.getElementById("url").value, key: key.value,
    });
    key.value = "";
    all = got;
    lists.delete(got.id);
    const v = all.vendors.find((v) => v.id === got.id);
    v.models.length + v.voices.length ? home() : models(v.id, false);
  };
  const box = el("form", { onsubmit: (e) => (e.preventDefault(), act(save, bad, send)) },
    el("h1", {}, old ? `改 ${old.name}` : `加 ${p?.name ?? "别的厂商"}`),
    p ? null : [...place.flat(), el("label", { htmlFor: "kind" }, "接口"), kind],
    local
      ? el("p", {}, "模型就在这台电脑上，不用 key。先装好 Ollama 并打开它。")
      : [el("label", { htmlFor: "key" }, "key"), el("div", { className: "row" }, key, look),
        el("p", { className: "faint" },
          p?.page ? [el("a", { href: p.page, target: "_blank" }, `去 ${p.name} 的网站拿 key`), "。拿到以后复制，粘贴到上面。"] : null,
          "只存进系统的凭据管理器，只会发给这一家，大模型看不到。")],
    start.kind === "anthropic" || !p ? el("div", { id: "deep" }, el("label", { htmlFor: "effort" }, "想得多深"), deep) : null,
    p ? el("details", {}, el("summary", {}, "名字和地址，一般不用改"), place.flat()) : null,
    bad,
    el("div", { className: "row end" }, button("返回", old ? home : choose), save));
  show(old ? home : choose, box);
  if (!p) {
    const only = () => (document.getElementById("deep").hidden = kind.value !== "anthropic");
    kind.onchange = only;
    only();
  }
  (p ? key : document.getElementById("name")).focus();
}

// ---- 选模型 ----

const SPEECH = /asr|whisper|transcri|speech|sensevoice|paraformer|stt/i;
const OTHER = /embed|rerank|tts|image|video|moderation|cogview|dall-e|sora|flux|diffusion|kolors|(^|\/)wan|bge-|realtime/i;

async function models(id, voice) {
  const v = all.vendors.find((v) => v.id === id);
  const bad = note("bad");
  const p = preset(v);
  const tab = (text, on) => el("button", { type: "button", "aria-pressed": voice === on, onclick: () => models(id, on) }, text);
  const find = el("input", { type: "search", placeholder: "找一个", "aria-label": "找一个" });
  const every = el("input", { type: "checkbox" });
  const list = el("div", { className: "list" });
  const name = el("input", { placeholder: "列表里没有的，把名字写在这里", "aria-label": "模型的名字", spellcheck: false });
  const add = button("加上", () => act(add, bad, async () => {
    await set(name.value.trim(), true);
    name.value = "";
    draw();
  }));
  name.onkeydown = (e) => e.key === "Enter" && !e.isComposing && add.click();
  // 勾完马上按“好了”时，等存好再回去，不然看到的是旧的。
  let saving = Promise.resolve();
  const set = (model, on) => (saving = (async () => (all = await x.call("model", { id, model, voice, on })))());
  const done = () => saving.then(home, () => (saving = Promise.resolve()));
  const chosen = () => all.vendors.find((v) => v.id === id)[voice ? "voices" : "models"];
  const common = (voice ? p?.voices : p?.models) ?? [];
  const more = el("label", { style: "font-weight:400;display:flex;gap:8px;align-items:center" }, every, "看全部");

  function draw() {
    const got = lists.get(id) ?? [];
    const fits = (m) => (voice ? SPEECH.test(m) && !/tts/i.test(m) : !SPEECH.test(m) && !OTHER.test(m));
    const mine = chosen();
    const names = [...new Set([...mine, ...common, ...got])];
    const word = find.value.trim().toLowerCase();
    const shown = names.filter((m) => m.toLowerCase().includes(word) &&
      (every.checked || word || mine.includes(m) || common.includes(m) || fits(m)));
    find.hidden = names.length < 9;
    more.hidden = got.every(fits);
    list.replaceChildren(...shown.map((m) => {
      const box = el("input", { type: "checkbox", checked: mine.includes(m) });
      box.onchange = () => act(box, bad, () => set(m, box.checked)).then((ok) => ok || (box.checked = !box.checked));
      return el("label", {}, box, el("span", {}, m, common.includes(m) ? el("span", { className: "tag" }, "常用") : null));
    }));
    if (!shown.length) list.append(el("p", { className: "faint" }, lists.has(id) ? "没有找到，可以把名字写在下面" : "正在问它有哪些模型…"));
  }

  show(done,
    el("h1", {}, `${v.name}：用哪些${voice ? "语音模型" : "大模型"}`),
    hears(v) ? el("div", { className: "tabs" }, tab("大模型", false), tab("语音识别", true)) : null,
    el("p", { className: "faint" }, "可以勾几个，以后随时换。第一个勾上的马上就用。"),
    find, list, more, bad,
    el("div", { className: "row" }, name, add),
    el("div", { className: "row end" }, button("好了", done, "main")));
  find.oninput = every.onchange = draw;
  draw();
  if (lists.has(id)) return;
  try {
    lists.set(id, await x.call("list", { id }));
  } catch (e) {
    lists.set(id, []);
    // 只记这一次，下次打开再问。
    setTimeout(() => lists.delete(id));
    bad.replaceChildren(`没有拿到模型的列表：${e.message}。`, button("改 key", () => form(v), "plain"), button("再试一次", () => models(id, voice), "plain"));
  }
  if (list.isConnected) draw();
}

// ---- 打开 ----

addEventListener("keydown", (e) => e.key === "Escape" && !e.isComposing && back());
// 右键只用来粘贴，别的地方不弹出浏览器的菜单。
addEventListener("contextmenu", (e) => e.target.matches("input") || e.preventDefault());

const load = async (what) => {
  try {
    all = await x.call(what);
    home();
  } catch (e) {
    show(back, el("h1", {}, "读不出原来的设置"), el("p", { className: "bad" }, e.message),
      el("p", {}, "可以重新设置。坏掉的那一份会改个名字留着，key 不受影响。"),
      el("div", { className: "row end" }, button("重新设置", () => load("reset"), "main")));
  }
};
load("state");
