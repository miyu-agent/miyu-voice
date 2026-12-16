// 「认识的人」后台页（施工 LV-33 丙）：通道、字、颜色，页顶一排（标题、添加），下面每人一张卡片（名字、主人的标记、描述、登记于
// 哪一天；编辑、重录、删除）。添加、编辑、重录的浮动卡片在 sheet.js。
//
// - 页面跑在网页给的隔离框里：只经网页交来的 MessagePort 照 JSON-RPC 2.0 说，方法 context、call（转 package.call → 包的
//   method.call，回的是 Promise）；推送 theme.changed。调的包的方法：people.list、people.remove（这里），people.enroll.start、
//   people.enroll.status、people.enroll.cancel、people.update（sheet.js）。
// - 字照网页界面的语言（context 的 language）挑，没给的照浏览器的（navigator.language）；中文、英文、日文。
// - 包没有在运行、方法调不通时显示「对话引擎没有在运行」和重试，不白屏。
import { h, say, useLanguage, day, codeOf } from './ui.js';
import { openSheet } from './sheet.js';

(() => {
  const COLORS = {
    accent: '--accent', surface: '--surface', surface_2: '--surface-2', text: '--text', text_soft: '--text-soft',
    line: '--line', danger: '--danger',
  };
  /** 点了第一下「删除」以后等第二下多久。 */
  const DELETE_ARMED_MS = 3000;
  const app = /** @type {HTMLElement} */ (document.getElementById('app'));
  let channel = null;
  let list = null;

  class Channel {
    constructor(port) {
      this.port = port;
      this.n = 0;
      this.waiting = new Map();
      this.handlers = {};
      port.onmessage = (event) => this.receive(event.data);
    }

    receive(message) {
      if (!message || typeof message !== 'object') return;
      if (message.id == null) {
        if (typeof message.method === 'string') this.handlers[message.method]?.(message.params ?? {});
        return;
      }
      const waiter = this.waiting.get(message.id);
      if (!waiter) return;
      this.waiting.delete(message.id);
      if (!message.error) return waiter.resolve(message.result);
      const { message: text, code, data } = message.error;
      waiter.reject(Object.assign(new Error(text ?? String(code)), { code, data: data ?? null }));
    }

    call(method, params) {
      return new Promise((resolve, reject) => {
        const id = ++this.n;
        this.waiting.set(id, { resolve, reject });
        this.port.postMessage(params === undefined ? { jsonrpc: '2.0', id, method } : { jsonrpc: '2.0', id, method, params });
      });
    }

    on(method, handler) { this.handlers[method] = handler; }
  }

  function look(theme, colors) {
    const root = document.documentElement;
    root.dataset.theme = theme === 'dark' ? 'dark' : 'light';
    for (const [name, variable] of Object.entries(COLORS)) {
      const color = colors?.[name];
      if (typeof color === 'string' && color) root.style.setProperty(variable, color);
      else root.style.removeProperty(variable);
    }
  }

  /** 正中间一句话；`again` 有的带一个「重试」。 */
  function centered(text, again) {
    app.className = 'boot';
    app.replaceChildren(h('p', { class: again ? 'error' : 'boot-wait', text }),
      again && h('button', { class: 'button primary', type: 'button', text: say('retry'), onclick: again }));
  }

  /** 调包的方法 `method`（经网页的 call 转 package.call）。 */
  const call = (method, params) => channel.call('call', params === undefined ? { method } : { method, params });

  const ui = {
    call,
    /** 改了人以后重读列表。 */
    reload: () => load(),
    /** 调不通的时候：整页换成「对话引擎没有在运行」和重试。 */
    down: () => centered(say('not_running'), start),
  };

  /** 一个人的卡片。 */
  function card(person) {
    let armed = 0;
    const remove = h('button', { class: 'button danger', type: 'button', text: say('delete') });
    remove.addEventListener('click', async () => {
      if (!armed) {
        remove.textContent = say('delete_again');
        armed = setTimeout(() => { armed = 0; remove.textContent = say('delete'); }, DELETE_ARMED_MS);
        return;
      }
      clearTimeout(armed);
      remove.disabled = true;
      try {
        await call('people.remove', { id: person.id });
        await load();
      } catch (error) {
        if (codeOf(error) === 'not_running') ui.down();
        else await load();
      }
    });
    const enrolled = day(person.enrolled_at);
    return h('li', { class: 'card' },
      h('div', { class: 'who' },
        h('div', { class: 'line' },
          h('span', { class: 'name', text: person.name }),
          person.owner && h('span', { class: 'badge', text: say('owner_badge') })),
        person.note ? h('p', { class: 'note', text: person.note }) : null,
        h('p', { class: 'meta', text: enrolled ? say('enrolled_on', { day: enrolled }) : say('enrolled_unknown') })),
      h('div', { class: 'card-actions' },
        h('button', { class: 'button', type: 'button', text: say('edit'), onclick: () => openSheet(ui, { mode: 'edit', person }) }),
        h('button', { class: 'button', type: 'button', text: say('rerecord'), onclick: () => openSheet(ui, { mode: 'rerecord', person }) }),
        remove));
  }

  function render(people) {
    const add = () => openSheet(ui, { mode: 'add' });
    if (!people.length) {
      list.replaceChildren(h('div', { class: 'empty' },
        h('p', { text: say('empty') }),
        h('button', { class: 'button primary', type: 'button', text: say('add'), onclick: add })));
      return;
    }
    list.replaceChildren(h('ul', { class: 'cards' }, people.map(card)));
  }

  async function load() {
    try {
      const got = await call('people.list');
      if (!app.classList.contains('shell')) shell();
      render(Array.isArray(got?.people) ? got.people : []);
    } catch {
      ui.down();
    }
  }

  function shell() {
    list = h('section', { class: 'list' });
    const add = h('button', { class: 'button primary', type: 'button', text: say('add'), onclick: () => openSheet(ui, { mode: 'add' }) });
    const bar = h('header', { class: 'bar' }, h('h1', { text: say('title') }), h('span', { class: 'spacer' }), add);
    app.className = 'shell';
    app.replaceChildren(bar, h('main', { class: 'page' }, list));
  }

  async function start() {
    centered(say('loading'));
    try {
      const context = await channel.call('context');
      look(context?.theme, context?.colors);
      // 界面语言照网页界面给的（context.language），和别的包的页面一样；没给才照浏览器的。
      if (context?.language) {
        document.documentElement.lang = useLanguage(context.language);
        document.title = say('title');
      }
    } catch {
      look('light', null);
    }
    app.className = 'boot';
    await load();
  }

  const language = useLanguage(navigator.language);
  document.documentElement.lang = language;
  document.title = say('title');

  window.addEventListener('message', (event) => {
    if (channel || event.source !== window.parent || event.data?.miyu !== 'port' || !event.ports?.[0]) return;
    channel = new Channel(event.ports[0]);
    channel.on('theme.changed', (params) => look(params.theme, params.colors));
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible' && app.classList.contains('shell')) load();
    });
    start();
  });
  centered(say('loading'));
})();
