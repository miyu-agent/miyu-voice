// 添加、编辑、重录的浮动卡片（施工 LV-33 丙）。添加的三步在同一张卡片里：填名字、描述、「主人」开关 → 开始录制（照着念的一段话、
// 进度环、音量条，每 200 毫秒问一次 people.enroll.status）→ 录好了（完成、重录）或者没录成（再试一次）。编辑只改名字、描述、
// 是不是主人（people.update）；重录直接开始录这个人（people.enroll.start 带 id）。设成主人（添加时打开开关、编辑时从否改成是）
// 要先确认一次。名字、描述是人写的字，只经 textContent、value 放进页面。
import { h, say, passage, codeOf, reasonOf, confirmed } from './ui.js';

/** 问一次登记进度隔多久。 */
const POLL_MS = 200;
/** 进度环的半径（SVG 的单位，同 index.html 里的 r）。 */
const RING_R = 52;
const RING_C = 2 * Math.PI * RING_R;

/** 拷一份 index.html 里的 `<template id="…">`（进度环、对勾）。 */
function drawing(id) {
  const template = /** @type {HTMLTemplateElement} */ (document.getElementById(id));
  return /** @type {SVGElement} */ (template.content.firstElementChild.cloneNode(true));
}

/** 一句出错的话：调不通、引擎没起来的是「对话引擎没有在运行」。 */
function explain(error) {
  const code = codeOf(error);
  if (code === 'not_running' || code === 'not_ready') return say('not_running');
  if (code === 'busy') return say('busy');
  if (code === 'bad_name') return say('bad_name');
  if (code === 'full') return say('full');
  return say('failed_other', { reason: reasonOf(error) });
}

/** 开一张卡片：`mode` 是 `add`、`edit`、`rerecord`；后两种带 `person`（people.list 的一条）。 */
export function openSheet(ui, { mode, person }) {
  const title = h('h2', { text: say(mode === 'add' ? 'add_title' : mode === 'edit' ? 'edit_title' : 'rerecord_title') });
  const body = h('div', { class: 'step' });
  const dialog = h('dialog', { class: 'sheet people' }, title, body);
  /** 录着的时候是真：关卡片要先取消。 */
  let recording = false;
  /** 存下过人（录好了、改好了）：关卡片以后重读列表。 */
  let changed = false;
  let timer = 0;
  let closed = false;

  // 第一步的几格（编辑也用）。
  const name = h('input', { maxlength: '64', value: person?.name ?? '', autocomplete: 'off' });
  const note = h('input', { maxlength: '200', value: person?.note ?? '', autocomplete: 'off' });
  const owner = h('input', { type: 'checkbox', role: 'switch', class: 'switch' });
  owner.checked = person?.owner === true;
  const wasOwner = person?.owner === true;
  owner.addEventListener('change', async () => {
    if (!owner.checked || wasOwner) return;
    const yes = await confirmed(say('confirm_owner', { name: name.value.trim() }), say('make_owner'), say('cancel'));
    if (!yes) owner.checked = false;
  });
  const failed = h('p', { class: 'note error' });
  const field = (label, input, hint) => h('label', { class: 'field' }, h('span', { text: label }), input, hint && h('small', { text: hint }));
  const button = (text, kind, onclick) => h('button', { class: `button ${kind}`, type: 'button', text, onclick });

  function form() {
    recording = false;
    const go = mode === 'edit' ? button(say('save'), 'primary', save) : button(say('start'), 'primary', begin);
    body.replaceChildren(h('div', { class: 'form' },
      field(say('name'), name),
      field(say('note'), note, say('note_hint')),
      h('label', { class: 'toggle' }, h('span', { text: say('owner') }), owner)),
    failed,
    h('div', { class: 'actions' }, h('span', { class: 'spacer' }), button(say('cancel'), '', () => dialog.close()), go));
    name.focus();
  }

  /** 第一步填的：名字必填。 */
  function typed() {
    failed.textContent = '';
    const typedName = name.value.trim();
    if (!typedName) {
      failed.textContent = say('need_name');
      return null;
    }
    return { name: typedName, note: note.value.trim(), owner: owner.checked };
  }

  async function save() {
    const got = typed();
    if (!got) return;
    const params = { id: person.id };
    if (got.name !== person.name) params.name = got.name;
    if (got.note !== (person.note ?? '')) params.note = got.note;
    if (got.owner !== wasOwner) params.owner = got.owner;
    try {
      await ui.call('people.update', params);
      changed = true;
      dialog.close();
    } catch (error) {
      failed.textContent = explain(error);
    }
  }

  function begin() {
    const got = typed();
    if (got) record(got);
  }

  /** 录制的样子：照着念的话、进度环、音量条、取消。交回更新进度用的几样。 */
  function recordingView() {
    const ring = drawing('ring');
    const arc = ring.querySelector('.ring-arc');
    arc.setAttribute('stroke-dasharray', String(RING_C));
    arc.setAttribute('stroke-dashoffset', String(RING_C));
    const left = h('span', { class: 'ring-text' });
    const fill = h('span', { class: 'level-fill' });
    body.replaceChildren(
      h('p', { class: 'read-hint', text: say('read_this') }),
      h('blockquote', { class: 'passage', text: passage() }),
      h('div', { class: 'ring-box' }, ring, left),
      h('div', { class: 'level', role: 'presentation' }, fill),
      failed,
      h('div', { class: 'actions' }, h('span', { class: 'spacer' }), button(say('cancel'), '', cancel)));
    return { arc, left, fill };
  }

  /** 开始录：`params` 是 people.enroll.start 的参数。 */
  async function record(params) {
    failed.textContent = '';
    const view = recordingView();
    view.left.textContent = say('say_more', { n: 10 });
    recording = true;
    try {
      await ui.call('people.enroll.start', params);
    } catch (error) {
      recording = false;
      const code = codeOf(error);
      if (mode === 'add' && (code === 'bad_name' || code === 'full')) {
        form();
        failed.textContent = explain(error);
      } else {
        failure(explain(error), params);
      }
      return;
    }
    poll(view, params);
  }

  async function poll(view, params) {
    if (closed || !recording) return;
    let status;
    try {
      status = await ui.call('people.enroll.status');
    } catch (error) {
      recording = false;
      failure(explain(error), params);
      return;
    }
    if (closed || !recording) return;
    const target = Number(status?.target_ms) || 1;
    const voiced = Math.min(Number(status?.voiced_ms) || 0, target);
    if (status?.state === 'recording') {
      view.arc.setAttribute('stroke-dashoffset', String(RING_C * (1 - voiced / target)));
      view.left.textContent = say('say_more', { n: Math.max(0, Math.ceil((target - voiced) / 1000)) });
      view.fill.style.width = `${Math.round(Math.min(Math.max(Number(status.level) || 0, 0), 1) * 100)}%`;
      timer = setTimeout(() => poll(view, params), POLL_MS);
    } else if (status?.state === 'done') {
      recording = false;
      changed = true;
      done(status.person);
    } else if (status?.state === 'failed') {
      recording = false;
      failure(status.error === 'too_quiet' ? say('too_quiet') : say('failed_other', { reason: String(status.error ?? '') }), params);
    } else {
      // 别处取消了。
      recording = false;
      if (mode === 'add') form(); else dialog.close();
    }
  }

  async function cancel() {
    clearTimeout(timer);
    recording = false;
    try { await ui.call('people.enroll.cancel'); } catch { /* 调不通的照样关 */ }
    if (mode === 'add') form(); else dialog.close();
  }

  /** 录好了：进度环变成对勾，「完成」「重录」。重录照存下的这个人（带编号）再录一次。 */
  function done(saved) {
    const ring = drawing('check');
    body.replaceChildren(
      h('div', { class: 'ring-box' }, ring),
      h('p', { class: 'result', text: say('recorded') }),
      h('div', { class: 'actions' }, h('span', { class: 'spacer' }),
        button(say('record_again'), '', () => record({ name: saved?.name ?? '', id: saved?.id })),
        button(say('done'), 'primary', () => dialog.close())));
  }

  /** 没录成：原因和「再试一次」。 */
  function failure(text, params) {
    body.replaceChildren(
      h('p', { class: 'result error', text }),
      h('div', { class: 'actions' }, h('span', { class: 'spacer' }),
        button(say('cancel'), '', () => dialog.close()),
        button(say('try_again'), 'primary', () => record(params))));
  }

  dialog.addEventListener('cancel', (event) => {
    if (recording) { event.preventDefault(); cancel(); }
  });
  dialog.addEventListener('close', () => {
    closed = true;
    clearTimeout(timer);
    if (recording) ui.call('people.enroll.cancel').catch(() => {});
    dialog.remove();
    if (changed) ui.reload();
  });
  document.body.append(dialog);
  dialog.showModal();
  if (mode === 'rerecord') record({ name: person.name, id: person.id });
  else form();
}
