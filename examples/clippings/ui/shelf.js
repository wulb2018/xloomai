'use strict';
const byId = id => document.getElementById(id);
const body = byId('excerpt');
const source = byId('source');
const search = byId('search');
const notice = text => { byId('status').textContent = text; };
let revision = null;
let archived = false;
let page = 0;
let busy = false;
let queryTimer;

function setBusy(value, reading = false) {
  busy = value;
  for (const control of document.querySelectorAll('button, input, textarea')) {
    if (value && reading && control.tagName !== 'BUTTON') continue;
    control.disabled = value || (revision === null && control.id !== 'refresh');
  }
  if (!value) {
    byId('prev').disabled = page === 0;
    byId('next').disabled = page + 1 >= pages;
  }
}

let pages = 0;
function render(shelf) {
  revision = shelf.revision;
  byId('capacity').textContent = '本地摘录簿 · ' + (shelf.active + shelf.archived) + ' / 64';
  byId('inbox').textContent = '待回看 ' + shelf.active;
  byId('archive').textContent = '已归档 ' + shelf.archived;
  byId('inbox').setAttribute('aria-pressed', String(!archived));
  byId('archive').setAttribute('aria-pressed', String(archived));
  const list = byId('shelf');
  list.replaceChildren();
  if (!shelf.found) {
    const note = document.createElement('p');
    note.className = 'empty';
    note.textContent = search.value.trim() ? '没有匹配的摘录。'
      : archived ? '归档的摘录会留在这里。' : '在上方写下你想再读的第一段话。';
    list.append(note);
  }
  for (const clip of shelf.items) {
    const item = document.createElement('article');
    const quote = document.createElement('blockquote');
    quote.textContent = clip.body;
    const row = document.createElement('div');
    row.className = 'row';
    const label = document.createElement('small');
    label.textContent = [clip.source, new Date(clip.saved).toLocaleDateString('zh-CN')].filter(Boolean).join('  ·  ');
    const action = document.createElement('button');
    action.textContent = clip.archived ? '恢复' : '归档';
    action.onclick = () => change('move_clip', {id: clip.id, archived: !clip.archived}, shelf.revision);
    row.append(label, action);
    item.append(quote, row);
    list.append(item);
  }
  pages = Math.ceil(shelf.found / 8);
  byId('pager').hidden = pages < 2;
  byId('position').textContent = (page + 1) + ' / ' + pages;
}

async function read() {
  const browse = () => x.call('browse', {query: search.value, archived, page});
  let shelf = await browse();
  if (!shelf.items.length && page) {
    page = Math.max(0, Math.ceil(shelf.found / 8) - 1);
    shelf = await browse();
  }
  render(shelf);
}

async function refresh(view = archived, number = page) {
  if (busy) return;
  clearTimeout(queryTimer);
  archived = view;
  page = number;
  const term = search.value;
  setBusy(true, true);
  try {
    await read();
    notice('');
  } catch (e) {
    revision = null;
    notice('无法读取，请刷新。' + e.message);
  } finally {
    setBusy(false);
    if (term !== search.value) scheduleSearch();
  }
}

async function change(name, args, expected) {
  if (busy || revision === null) return;
  clearTimeout(queryTimer);
  setBusy(true);
  let result;
  try {
    result = await x.call(name, {...args, expected});
    if ('ok' in result && name === 'collect') {
      body.value = source.value = search.value = '';
      archived = false;
      page = 0;
    }
    await read();
    notice(result.err || (name === 'collect' ? '已保存。' : args.archived ? '已归档。' : '已恢复。'));
  } catch (e) {
    revision = null;
    notice((result && 'ok' in result ? '已完成，列表未更新。' : '请先刷新核对，再决定是否重试。') + e.message);
  } finally {
    setBusy(false);
  }
}

byId('save').onclick = () => change('collect', {body: body.value, source: source.value}, revision);
byId('compose').onkeydown = event => {
  if (event.ctrlKey && event.key === 'Enter' && !event.isComposing && !event.repeat) {
    event.preventDefault();
    byId('save').click();
  }
};
byId('refresh').onclick = () => refresh();
byId('inbox').onclick = () => refresh(false, 0);
byId('archive').onclick = () => refresh(true, 0);
byId('prev').onclick = () => refresh(archived, page - 1);
byId('next').onclick = () => refresh(archived, page + 1);
function scheduleSearch() {
  clearTimeout(queryTimer);
  queryTimer = setTimeout(() => refresh(archived, 0), 240);
}
search.oninput = event => {
  if (!event.isComposing) scheduleSearch();
};
refresh();
