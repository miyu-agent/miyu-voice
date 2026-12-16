// 几处共用的（施工 LV-33 丙）：造元素、字、日子、错误码、问一句。
import { TEXTS } from './texts.js';

const said = { table: TEXTS.en, language: 'en' };

/** 照浏览器的语言挑字（`zh-CN` 取头一段），没有的照英文。 */
export function useLanguage(language) {
  const head = String(language ?? '').toLowerCase().split(/[-_]/)[0];
  said.table = TEXTS[head] ?? TEXTS.en;
  said.language = TEXTS[head] ? head : 'en';
  return said.language;
}

/** 字 `key`，`{名字}` 照 `fields` 换。 */
export function say(key, fields = {}) {
  const template = said.table[key] ?? TEXTS.en[key];
  if (template == null) return key;
  return template.replace(/\{([a-z_]+)\}/g, (match, name) => (name in fields ? String(fields[name]) : match));
}

/** 照着念的那段话：这种语言的几段里随便挑一段。 */
export function passage() {
  const all = said.table.passages ?? TEXTS.en.passages;
  return all[Math.floor(Math.random() * all.length)];
}

/** 造一个元素：`text` 是字（一律当字放，不当 HTML），`on…` 是事件，别的是属性；孩子是元素或字。 */
export function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value == null || value === false) continue;
    if (key === 'class') el.className = value;
    else if (key === 'text') el.textContent = value;
    else if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? '' : String(value));
  }
  el.append(...children.flat().filter((child) => child != null && child !== false));
  return el;
}

/** 毫秒的时刻写成本地的日子（照页面的语言）；不知道的是空的。 */
export function day(at) {
  if (typeof at !== 'number') return '';
  const date = new Date(at);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleDateString(said.language, { year: 'numeric', month: 'long', day: 'numeric' });
}

/** 包回的错误码（核心把它放在 `data.code`）；调不通的（程序没在跑、方法没登记、没回应）交回 `not_running`。 */
export function codeOf(error) {
  const reason = error?.data?.reason;
  if (['program_not_running', 'unregistered', 'method_timeout', 'unknown_package'].includes(reason)) return 'not_running';
  return error?.data?.code ?? reason ?? '';
}

/** 包回的原话（网页把包的错包在 `data.message` 里）。 */
export function reasonOf(error) {
  return error?.data?.message ?? error?.message ?? String(error);
}

/** 页面里的对话框问一句：按 `yes` 交回真。 */
export function confirmed(question, yes, no) {
  return new Promise((resolve) => {
    const button = (text, value, kind) => h('button', {
      class: `button ${kind}`, type: 'button', text, onclick: () => dialog.close(value),
    });
    const dialog = h('dialog', { class: 'sheet confirm' },
      h('p', { text: question }),
      h('div', { class: 'actions' }, h('span', { class: 'spacer' }), button(no, 'no', ''), button(yes, 'yes', 'primary')));
    dialog.addEventListener('close', () => { dialog.remove(); resolve(dialog.returnValue === 'yes'); });
    document.body.append(dialog);
    dialog.showModal();
  });
}
