(() => {
  const B = NBBoard;
  const { box, line, center, bounds, inside } = B;
  const paths = {
    select: 'M3 2.5 18 9l-6 2-2 6.5Z',
    hand: 'M6 10V5a1.4 1.4 0 0 1 2.8 0v4-6a1.4 1.4 0 1 1 2.8 0v6-5a1.4 1.4 0 1 1 2.8 0v6-3a1.4 1.4 0 1 1 2.8 0v5c0 7-8 9-12 4l-3-5c-.8-2 1-3 2.3-1.5L6 11Z',
    pen: 'M2 17l1-4L14 2q1-1 2 0l2 2q1 1 0 2L7 17l-5 1M12 4l4 4M4 13l3 3',
    marker: 'M2 14l4-4-1-1 8-7 5 5-7 8-1-1-4 4zM6 10l4 4M1 19h5',
    erase: 'M8 17h9M7 17l-5-5 10-10 6 6-9 9zM6 8l6 6',
    sticky: 'M2.5 3h15v10L13 17.5H2.5ZM12 17v-5h5',
    text: 'M3 6V3h14v3M10 3v14M7 17h6',
    rect: 'M3 3h14v14H3z',
    oval: 'M18 10a8 8 0 1 1-16 0 8 8 0 0 1 16 0',
    frame: 'M2 5h16M5 2v16M15 2v16M2 15h16',
    arrow: 'M3 17L17 3M7 3h10v10',
    connector: 'M2 5h6q2 0 2 2v6q0 2 2 2h6M1 3v4M19 13v4',
    image: 'M2 3h16v14H2zM2 14l5-5 4 4 3-3 4 4M14 7a1 1 0 1 1-2 0 1 1 0 1 1 2 0',
    comment: 'M18 9a7.8 7.8 0 0 1-11 7l-5 2 1.4-5A8 8 0 1 1 18 9zM7 9h6',
    undo: 'M3 8h9a4.5 4.5 0 0 1 0 9H8M7 3 2 8l5 5',
    redo: 'M17 8H8a4.5 4.5 0 0 0 0 9h4M13 3l5 5-5 5',
    map: 'M2 4l5-2 6 2 5-2v14l-5 2-6-2-5 2ZM7 2v14M13 4v14',
    up: 'M2 10l8-6 8 6M2 15l8-6 8 6',
    down: 'M2 5l8 6 8-6M2 10l8 6 8-6',
    left: 'M3 2v16M7 5h10v3H7zM7 12h6v3H7z',
    middle: 'M10 1v4m0 3v4m0 3v4M2 5h16v3H2zM5 12h10v3H5z',
    top: 'M2 3h16M5 7v10h3V7zM12 7v6h3V7z',
    group: 'M2 2h16v16H2zM5 5h6v6H5zM9 11v4h6V9h-4',
    view: 'M1 10Q10-3 19 10Q10 23 1 10ZM13 10a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
    snap: 'M3 3v8a7 7 0 0 0 14 0V3h-4v8a3 3 0 0 1-6 0V3ZM3 7h4M13 7h4',
    grid: 'M4 4h.4M10 4h.4M16 4h.4M4 10h.4M10 10h.4M16 10h.4M4 16h.4M10 16h.4M16 16h.4'
  };
  const tools = [
    ['select', 'Выделение', 'V'], ['hand', 'Рука', 'H'], ['pen', 'Карандаш', 'P'],
    ['marker', 'Маркер', 'M'], ['erase', 'Ластик', 'E'], ['text', 'Текст', 'T'],
    ['sticky', 'Стикер', 'S'], ['rect', 'Прямоугольник', 'R'], ['oval', 'Эллипс', 'O'],
    ['arrow', 'Стрелка', 'A'], ['connector', 'Соединитель', 'L'], ['frame', 'Фрейм', 'F'],
    ['comment', 'Комментарий', 'C']
  ];
  const groups = [
    ['Навигация',['select','hand']],
    ['Рисование',['pen','marker','erase']],
    ['Заметки',['text','sticky','comment']],
    ['Фигуры',['rect','oval','frame']],
    ['Связи',['arrow','connector']]
  ];
  const quick = ['select','hand','pen','text','sticky'];
  const colors = { ink: 'Контрастный', sun: 'Янтарь', mint: 'Мята', sky: 'Небо', lilac: 'Сирень', rose: 'Коралл' };
  const defaults = { sticky: 'sun', marker: 'sun', rect: 'sky', oval: 'lilac', arrow: 'ink', connector: 'ink' };
  const icon = (name, size = 18) => paths[name] ?
    `<svg aria-hidden="true" viewBox="0 0 20 20" width="${size}" height="${size}" fill="none" stroke="currentColor"
       stroke-linejoin="round" stroke-linecap="round" stroke-width="1.45"><path d="${paths[name]}"/></svg>` : NB.icon(name, size);
  function button(action, label, glyph = action, text = '', extra = '') {
    return `<button type="button" data-act="${action}" title="${label}" aria-label="${label}" ${extra}>${glyph ? icon(glyph) : ''}${text}</button>`;
  }

  const boxAt = (a,b) => ({ x: Math.min(a.x,b.x), y: Math.min(a.y,b.y), w: Math.abs(b.x-a.x), h: Math.abs(b.y-a.y) });
  const clamp = (v,min,max) => Math.min(max, Math.max(v,min));
  const offset = (rect, dx, dy) => ({ ...rect, x: rect.x + dx, y: rect.y + dy });
  let clipboard = [], connection;

  window.renderBoard = root => {
    const { state, esc, save } = NB;
    const prefs = state.prefs;
    const board = B.data();
    const surface = document.createElement('section');
    surface.className = 'canvas board-palette';
    surface.tabIndex = 0;
    surface.setAttribute('aria-label', 'Доска');
    surface.innerHTML = `
      <div class="board-stage"></div>
      <div class="board-box" hidden></div>
      <div class="board-controls board-history">
        ${button('undo','Отменить · ⌘Z')}${button('redo','Повторить · ⌘⇧Z')}
      </div>
      <div class="board-actions">
        ${button('contents','Содержание доски','list')}
        ${button('add','Добавить на доску','plus','Добавить')}
        ${button('options','Параметры доски','more')}
      </div>
      <div class="board-controls board-inspector" hidden></div>
      <div class="board-dock" role="toolbar" aria-label="Инструменты доски">
        ${groups.map(([label, keys]) => `<div class="board-controls" role="group" aria-label="${label}">
          ${keys.map(key => {
            const [,name,shortcut] = tools.find(([id]) => id === key);
            return button(key,name + ' · ' + shortcut,key,'',quick.includes(key) ? 'data-tool data-quick' : 'data-tool');
          }).join('')}</div>`).join('')}
        <div class="board-controls">
          ${button('image','Изображение · I')}
          ${button('tools','Другие инструменты','more','','data-quick')}
        </div>
      </div>
      <div class="board-controls board-zoom">
        ${button('map','Мини-карта','map','<span>Мини-карта</span>','aria-pressed="false"')}
        ${button('minus','Уменьшить · −')}
        ${button('reset','Масштаб 100%','', '100%')}${button('plus','Увеличить · +')}${button('fit','Показать всё · 0','expand')}
        ${button('selection','Показать выделение · 1','group','','hidden')}
      </div>
      <svg class="board-map" hidden tabindex="0" role="img" aria-label="Мини-карта. Стрелки перемещают видимую область"></svg>
      <div class="board-menu" hidden></div>
      <div class="board-message" role="status" hidden></div>
      <div class="board-pointer" hidden>${icon('select', 22)}<span>Второе окно</span></div>`;
    root.append(surface);
    const el = s => surface.querySelector(s);
    const stage = el('.board-stage'), overlay = el('.board-box'), inspector = el('.board-inspector');
    const popup = el('.board-menu'), mini = el('.board-map'), message = el('.board-message');
    const view = board.view ??= { x: 0, y: 0, scale: 1 };
    const stack = B.history();
    const selected = new Set(), nodes = new Map();
    const chosen = () => board.items.filter(t => selected.has(t.id));
    const lookup = id => board.items.find(t => t.id === id);
    const world = p => ({ x: (p.x - view.x) / view.scale, y: (p.y - view.y) / view.scale });
    const screen = event => {
      const rect = surface.getBoundingClientRect();
      return { x: event.clientX - rect.left, y: event.clientY - rect.top };
    };
    const midpoint = () => world({ x: surface.clientWidth / 2, y: surface.clientHeight / 2 });
    let tool = 'select', gesture, space, timer;
    const palette = { ...defaults }, thickness = { pen: 3, marker: 16, arrow: 2, connector: 2 };
    const itemColor = () => palette[tool] || 'ink';

    function notice(text) {
      message.hidden = false;
      message.textContent = text;
      clearTimeout(timer);
      timer = setTimeout(() => message.hidden = true, 3100);
    }
    function record(before) {
      B.remember(before);
      save(true);
      paint();
    }
    function change(apply) {
      const before = structuredClone(board.items);
      apply();
      record(before);
    }
    function travel(from,to) {
      if (!from.length) return;
      to.push(board.items);
      board.items = from.pop();
      selected.clear();
      save(true);
      paint();
    }
    function map() {
      if (mini.hasAttribute('hidden')) return;
      const visible = { ...world({x:0,y:0}), w: surface.clientWidth/view.scale, h: surface.clientHeight/view.scale };
      const area = bounds([...board.items,visible]);
      const unit = Math.max(area.w / 166, area.h / 98);
      mini.setAttribute('viewBox', `${center(area).x - 91*unit} ${center(area).y - 57*unit} ${182*unit} ${114*unit}`);
      const rect = (t, fill, stroke = 'none') => `<rect x="${t.x}" y="${t.y}" width="${t.w}" height="${t.h}"
        rx="${unit*2}" fill="${fill}" stroke="${stroke}" stroke-width="${1.5*unit}"/>`;
      mini.innerHTML = board.items.map(t => {
        const stroke = selected.has(t.id) ? 'var(--accent)' : t.kind === 'frame' ? 'var(--muted)' : 'none';
        return rect(t, t.kind === 'frame' ? 'none' : t.color ? `var(--board-${t.color})` : 'var(--muted)', stroke);
      }).join('') + `<g fill-opacity=".09">${rect(visible,'var(--accent)','var(--accent)')}</g>`;
    }

    function outline(area, handles = false) {
      overlay.hidden = !area;
      if (!area) return;
      Object.assign(overlay.style, {
        left: view.x + area.x * view.scale + 'px', top: view.y + area.y * view.scale + 'px',
        width: area.w * view.scale + 'px', height: area.h * view.scale + 'px'
      });
      if (handles !== Boolean(overlay.children.length)) {
        overlay.innerHTML = handles ? ['nw','ne','sw','se'].map(key => `<i data-handle="${key}"></i>`).join('') : '';
      }
    }

    function pan() {
      stage.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
      stage.style.setProperty('--board-inverse', 1 / view.scale);
      const step = 20 * view.scale * (view.scale < .6 ? 2 : 1);
      surface.style.backgroundSize = `${step}px ${step}px`;
      surface.style.backgroundPosition = `${view.x}px ${view.y}px`;
      surface.classList.toggle('grid', prefs.grid);
      el('[data-act=reset]').textContent = Math.round(view.scale * 100) + '%';
      el('[data-act=plus]').disabled = view.scale >= 4;
      el('[data-act=minus]').disabled = view.scale <= .05;
      outline(selected.size ? bounds(chosen()) : null, true);
      map();
    }

    function focus(area, scale) {
      view.scale = clamp(scale, .05, 4);
      view.x = surface.clientWidth/2 - center(area).x * view.scale;
      view.y = surface.clientHeight/2 - center(area).y * view.scale;
      pan();
    }
    function fit(items = board.items) {
      const area = bounds(items);
      const width = surface.clientWidth - (surface.clientWidth < 640 ? 36 : 104);
      const height = surface.clientHeight - (surface.clientWidth < 830 ? 205 : 168);
      focus(area, items.length ? Math.min(width/area.w, height/area.h, 1.18) : 1);
    }
    function zoom(value, target = { x: surface.clientWidth / 2, y: surface.clientHeight / 2 }) {
      const at = world(target);
      view.scale = clamp(value, .05, 4);
      view.x = target.x - at.x * view.scale;
      view.y = target.y - at.y * view.scale;
      pan();
    }
    function paint() {
      B.reconnect(board.items);
      const focused = document.activeElement.closest('.board-item')?.dataset.id;
      nodes.clear();
      stage.replaceChildren();
      for (const item of board.items) {
        const node = B.node(item);
        const link = item.kind === 'sticky' && B.taskLink(item);
        const label = node.textContent || item.text || node.querySelector('img')?.alt;
        if (link) node.insertAdjacentHTML('beforeend', `<small>${NB.icon(link.view || 'link',12)}${esc(link.id)}</small>`);
        node.tabIndex = 0;
        node.setAttribute('role','group');
        node.setAttribute('aria-label', [tools.find(([key]) => key === item.kind)?.[1], label,
          link?.id, link?.status].filter(Boolean).join(' · '));
        node.onfocus = () => {
          select([item]);
          const rect = node.getBoundingClientRect(), viewport = surface.getBoundingClientRect();
          if (rect.left < viewport.left || rect.right > viewport.right ||
              rect.top < viewport.top + 62 || rect.bottom > viewport.bottom - 72) fit([item]);
        };
        nodes.set(item.id, node);
        stage.append(node);
      }
      el('[data-act=undo]').disabled = !stack.past.length;
      el('[data-act=redo]').disabled = !stack.future.length;
      surface.classList.toggle('empty', board.items.length === 0);
      pan();
      controls();
      if (focused) (nodes.get(focused) || surface).focus({preventScroll:true});
      connection?.send();
    }

    function controls() {
      const items = chosen(), one = items.length === 1 && items[0];
      const kind = one ? one.kind : tool;
      const choices = [];
      const action = (...args) => choices.push(button(...args));
      const link = one && B.taskLink(one);
      if (one?.kind === 'sticky' && link) {
        const id = esc(link.id);
        if (link.status) action('linked', 'Показать задачу ' + id + ' ' + link.status.toLowerCase(), link.view, id + ' · ' + link.status);
        else action('linked', 'Открыть задачу ' + id, 'task', id);
      }
      const pageId = one && (one.source || one.kind === 'frame' && one.note);
      const page = pageId && NB.pageLink(pageId);
      if (page?.status) {
        action('source', 'Показать страницу «' + esc(page.title) + '» ' + page.status.toLowerCase(), page.view, page.status);
      } else if (page) {
        if (one.source) action('source','Открыть исходную страницу','file');
        else action('source','Открыть страницу фрейма','northeast');
      }
      if (window.NBAgent && (link?.task || !link && one?.kind === 'sticky' && one.text?.trim())) {
        action('agent',link ? 'Передать задачу в NervBot' : 'Передать стикер в NervBot','',NBAgent.mark() + 'NervBot');
      }
      const color = one?.color || itemColor();
      if (['pen','marker','arrow','connector','rect','oval','sticky','text','frame'].includes(kind)) {
        for (const [key,label] of Object.entries(colors)) {
          if (key === 'ink' && kind === 'sticky') continue;
          action('color',label,'','',`data-color="${key}" aria-pressed="${key === color}" style="--swatch:var(--board-${key})"`);
        }
      }
      if (one?.points || thickness[kind]) {
        const size = one?.stroke || thickness[kind];
        for (const n of kind === 'marker' ? [10,16,24] : [2,3,5]) {
          action('weight', 'Толщина ' + n, '', `<i style="height:${Math.min(10,n)}px"></i>`, `data-size="${n}" aria-pressed="${n === size}"`);
        }
      }
      if (one) {
        if (one.kind === 'sticky' && !link) action('convert','Превратить в задачу','task');
        if (one.task && link?.task) action('links','Показать связи','link');
        if (one.kind === 'frame' && !page?.status) action('page','Собрать страницу из фрейма','file');
        if (one.kind === 'link') action('open','Открыть ссылку','link');
        if (['text','sticky','rect','oval'].includes(kind)) {
          action('small','Уменьшить текст','minus');
          action('large','Увеличить текст','plus');
          action('bold','Жирный','','<b>B</b>',`aria-pressed="${!!one.bold}"`);
        }
        if (!one.points && one.kind !== 'image') action('edit', 'Открыть или редактировать · Enter', 'pen');
      }
      if (items.length > 1) {
        const grouped = items[0].group && items.every(t => t.group === items[0].group);
        action('group', grouped ? 'Разгруппировать' : 'Сгруппировать · ⌘G', 'group', '', `aria-pressed="${!!grouped}"`);
        action('left', 'Выровнять по левому краю');
        action('middle', 'Выровнять по центру');
        action('top', 'Выровнять по верхнему краю');
      }
      if (items.length) {
        action('up','На передний план');
        action('down','На задний план');
        action('copy','Дублировать · ⌘D');
        action('trash','Убрать с доски · Delete');
      }
      inspector.innerHTML = choices.join('');
      inspector.hidden = choices.length === 0;
      el('[data-act=selection]').hidden = !items.length;
      for (const [id,node] of nodes) node.classList.toggle('selected', selected.has(id));
      outline(items.length ? bounds(items) : null, true);
      map();
    }

    function choose(next, keep = false) {
      tool = next;
      popup.hidden = true;
      surface.dataset.tool = tool;
      surface.querySelectorAll('[data-tool]').forEach(btn => btn.setAttribute('aria-pressed', btn.dataset.act === tool));
      const extra = el('[data-act=tools]');
      extra.setAttribute('aria-pressed', !quick.includes(tool));
      extra.innerHTML = icon(quick.includes(tool) ? 'more' : tool);
      if (!keep) selected.clear();
      controls();
    }

    function select(items) {
      selected.clear();
      for (const item of items) selected.add(item.id);
      choose('select',true);
    }
    function insert(item) {
      change(() => {
        if (item.kind === 'frame') board.items.unshift(item);
        else board.items.push(item);
      });
      select([item]);
    }
    function remove(ids) {
      board.items = board.items.filter(t => !ids.has(t.id) && !ids.has(t.from) && !ids.has(t.to));
      for (const id of ids) selected.delete(id);
    }
    function copy(items) {
      if (!items.length) return;
      const ids = new Map(items.map(t => [t.id, crypto.randomUUID()]));
      const group = crypto.randomUUID();
      const copies = structuredClone(items).map(t => ({
        ...offset(t, 30, 30), id: ids.get(t.id), group: t.group && group,
        from: ids.get(t.from), to: ids.get(t.to)
      }));
      change(() => board.items.push(...copies));
      select(copies);
    }
    function editText(item, creating = false) {
      const original = nodes.get(item.id);
      const draft = B.node(item);
      const field = document.createElement('textarea');
      field.value = item.text || '';
      field.placeholder = 'Введите текст';
      field.spellcheck = prefs.spellcheck;
      field.setAttribute('aria-label', item.kind === 'sticky' ? 'Стикер' : 'Текст');
      draft.classList.add('board-editing');
      draft.replaceChildren(field);
      if (original) original.hidden = true;
      stage.append(draft);
      select([]);
      const padding = item.kind === 'sticky' ? 36 : 0;
      draft.style.width = Math.max(item.w, 96) + 'px';
      function resize() {
        field.style.height = 'auto';
        const height = Math.max(item.h - padding, field.scrollHeight);
        field.style.height = height + 'px';
        draft.style.height = height + padding + 'px';
      }
      resize();
      const rect = draft.getBoundingClientRect(), viewport = surface.getBoundingClientRect();
      if (rect.left < viewport.left || rect.right > viewport.right || rect.top < viewport.top + 60 ||
          rect.bottom > viewport.bottom - 80 || view.scale < .65) focus(item, 1);
      function finish(commit) {
        field.onblur = null;
        const text = field.value.trim();
        const dimensions = { w:draft.offsetWidth, h:draft.offsetHeight };
        draft.remove();
        if (original) original.hidden = false;
        if (!commit || !text || !creating && text === item.text) {
          if (!creating) select([item]);
        } else if (creating) insert({ ...item, ...dimensions, text });
        else {
          change(() => Object.assign(item, dimensions, { text }));
          select([item]);
        }
      }
      field.oninput = resize;
      field.onblur = () => finish(true);
      field.onkeydown = e => {
        if (e.isComposing || e.key !== 'Escape' && (e.key !== 'Enter' || e.shiftKey)) return;
        e.preventDefault();
        e.stopPropagation();
        finish(e.key === 'Enter');
        surface.focus({ preventScroll:true });
      };
      field.focus({ preventScroll:true });
      field.select();
    }
    function dialog(item, creating = false) {
      if (['sticky','text'].includes(item.kind)) return editText(item,creating);
      const names = { rect: 'Прямоугольник', oval: 'Эллипс', frame: 'Фрейм', comment: 'Комментарий', link: 'Ссылка' };
      const link = item.kind === 'link';
      const form = document.createElement('dialog');
      form.className = 'board-dialog';
      form.innerHTML = `<form>
        <header>${names[item.kind]}${button('close','Закрыть')}</header>
        ${item.author ? `<div>${NB.avatar(item.author)}${esc(item.author)}</div>` : ''}
        <textarea name="text" aria-label="${names[item.kind]}" rows="${link || item.kind === 'frame' ? 1 : 4}"
          spellcheck="${prefs.spellcheck}" autofocus placeholder="${link ? 'https://' : 'Введите текст'}">${esc(item.text)}</textarea>
        <footer><button type="button" data-act="cancel">Отмена</button>
          <button type="submit" class="nb-primary">${creating ? 'Добавить' : 'Сохранить'}</button></footer>
      </form>`;
      surface.append(form);
      const field = form.querySelector('textarea');
      field.oninput = () => field.setCustomValidity('');
      field.onkeydown = e => {
        if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
          e.preventDefault();
          field.form.requestSubmit();
        }
      };
      form.querySelectorAll('[type=button]').forEach(b => b.onclick = () => form.close());
      form.onclose = () => {
        form.remove();
        surface.focus({ preventScroll: true });
      };
      field.form.onsubmit = e => {
        e.preventDefault();
        const text = field.value.trim();
        if (link && !NBMedia.safeURL(text)) {
          field.setCustomValidity('Укажите полный адрес HTTP или HTTPS без логина и пароля.');
          return field.reportValidity();
        }
        if (!text && !['oval','rect'].includes(item.kind)) {
          field.setCustomValidity('Введите текст.');
          return field.reportValidity();
        }
        form.close();
        if (creating) insert({ ...item, text });
        else if (item.text !== text) change(() => item.text = text);
      };
      form.showModal();
      field.select();
    }
    function openTask(item) {
      const link = B.taskLink(item);
      if (!link) return notice('Задача недоступна.');
      if (link.status) return NB.go(link.view, link);
      NB.openTask(link.id);
    }
    function open(item) {
      if (!item || item.points) return;
      if (item.task) return openTask(item);
      if (item.kind === 'note') {
        if (NB.pageLink(item.note)) NB.go('note',item.note);
        else notice('Страница недоступна.');
      } else if (item.kind === 'file') NBMedia.download(item.file);
      else if (item.kind === 'image') fit([item]);
      else dialog(item);
    }

    function convert(sticky) {
      NB.newTask(id => {
        const before = structuredClone(board.items);
        const task = B.task(id, sticky.x, sticky.y);
        board.items[board.items.indexOf(sticky)] = { ...task, id:sticky.id, source:sticky.source, group:sticky.group };
        B.reconnect(board.items);
        B.remember(before);
        const note = state.notes.find(n => n.id === sticky.source);
        if (note) {
          const index = note.blocks.findIndex(block => block.uid === sticky.sourceBlock);
          note.blocks.splice(index < 0 ? note.blocks.length : index + 1, 0, { kind:'task', id });
        }
        // После сохранения задачи приложение создаёт холст заново.
        if (document.documentElement.dataset.motion !== 'on') return;
        requestAnimationFrame(() => {
          const node = root.querySelector(`.board-task[data-id="${sticky.id}"]`);
          if (!node) return;
          node.animate([{
            width: sticky.w + 'px', height: sticky.h + 'px', rotate: (sticky.tilt || 0) + 'deg',
            borderRadius: '3px', backgroundColor: `var(--board-${sticky.color})`, borderColor: 'transparent'
          }, {}], {duration: 480, easing: 'cubic-bezier(.25,.65,.25,1)'});
          node.querySelector('strong').animate([
            {transform:'translateY(-24px)', color:'#252124', offset:0},
            {color:'#252124', offset:.46}, {color:'var(--text)', offset:.48}, {}
          ], {duration: 360, easing:'ease-out'});
          for (const field of node.querySelectorAll(':scope > span')) {
            field.animate([{opacity:0}, {opacity:1}], {delay:130, duration:210, fill:'backwards'});
          }
        });
      }, sticky.text);
    }

    function place(item) {
      const p = midpoint();
      item.x = p.x - item.w/2;
      item.y = p.y - item.h/2;
      insert(item);
    }
    function upload(file, p = midpoint()) {
      function done(id) {
        if (!surface.isConnected || !id) return;
        const image = NBMedia.file(id);
        const w = Math.min(350, image.width);
        const h = image.height * w / image.width;
        insert(box('image', p.x-w/2, p.y-h/2, w, h, { file:id }));
      }
      if (file) NBMedia.load(file,true).then(done).catch(e => notice(e.message));
      else NBMedia.choose(true,done,notice);
    }
    function menu(name) {
      const rows = [];
      const entry = (key,label,glyph,extra='') => rows.push(button(key,esc(label),glyph,`<span>${esc(label)}</span>`,extra));
      if (name === 'tools') {
        for (const [key,label,shortcut] of tools) {
          if (!quick.includes(key)) entry('choose', label + ' · ' + shortcut, key, `data-choice="${key}" aria-pressed="${tool === key}"`);
        }
        entry('image','Изображение · I','image');
      } else if (name === 'contents') {
        for (const item of board.items) {
          if (item.points) continue;
          const label = nodes.get(item.id).getAttribute('aria-label') || item.kind;
          const glyph = item.kind === 'note' ? 'file' : item.kind;
          entry('locate',label,glyph,`data-link="${esc(item.id)}" aria-pressed="${selected.has(item.id)}"`);
        }
      } else if (name === 'options') {
        entry('grid', 'Точечная сетка', 'grid', `aria-pressed="${prefs.grid}"`);
        entry('snap', 'Привязка к сетке', 'snap', `aria-pressed="${prefs.snap}"`);
        entry('view', 'Второе окно для просмотра', 'view');
      } else if (name === 'add') {
        entry('tasks', 'Задача', 'task');
        entry('notes', 'Страница', 'file');
        entry('image', 'Изображение', 'image');
        entry('link', 'Ссылка', 'link');
        entry('frame', 'Фрейм', 'frame');
      } else {
        if (name === 'tasks') entry('new', 'Создать задачу', 'plus');
        for (const item of state[name]) {
          const task = name === 'tasks';
          const label = (task ? item.id + '  ' : '') + (item.title || 'Без названия');
          entry(task ? 'task' : 'note',label,task ? 'task' : 'file',`data-link="${esc(item.id)}"`);
        }
      }
      popup.innerHTML = rows.join('') || (name === 'contents' ? 'Доска пока пуста' : 'Нет страниц');
      popup.hidden = false;
      popup.dataset.name = name;
      popup.querySelector('button')?.focus();
    }

    function act(btn) {
      const name = btn.dataset.act;
      const items = chosen(), first = items[0];
      const single = fn => { if (first) change(() => fn(first)); };
      const { link, color, size } = btn.dataset;
      const wasOpen = !popup.hidden && popup.dataset.name === name;
      popup.hidden = true;
      if (wasOpen) return;
      if (btn.hasAttribute('data-tool')) return choose(name);
      switch (name) {
        case 'undo': return travel(stack.past, stack.future);
        case 'redo': return travel(stack.future, stack.past);
        case 'add': case 'options': case 'tasks': case 'notes': case 'tools': case 'contents': return menu(name);
        case 'choose': return choose(btn.dataset.choice);
        case 'locate': {
          const item = lookup(link);
          if (!item) return;
          select([item]);
          fit([item]);
          break;
        }
        case 'map': btn.setAttribute('aria-pressed',!mini.toggleAttribute('hidden')); return map();
        case 'minus': zoom(view.scale / 1.2); break;
        case 'plus': zoom(view.scale * 1.2); break;
        case 'reset': zoom(1); break;
        case 'fit': fit(); break;
        case 'selection': if (items.length) fit(items); break;
        case 'grid': case 'snap': prefs[name] = !prefs[name]; pan(); break;
        case 'view': return startViewer();
        case 'image': return upload();
        case 'frame': return choose('frame');
        case 'link': {
          const p = midpoint();
          return dialog(box('link', p.x - 126, p.y - 32, 252, 64), true);
        }
        case 'new': return NB.newTask(id => place(B.task(id,0,0)));
        case 'note': return place(box('note',0,0,240,68,{ note:link }));
        case 'task': {
          const existing = board.items.find(t => t.task === link);
          if (!existing) return place(B.task(link,0,0));
          select([existing]);
          focus(existing,1);
          break;
        }
        case 'source': return NB.go('note',first.source || first.note);
        case 'page': return B.pageForFrame(first);
        case 'links': return NBFocus.show(state.tasks.find(t => t.id === first.task), nodes.get(first.id));
        case 'linked': return openTask(first);
        case 'agent': {
          const task = B.taskLink(first);
          return NBAgent.open(task ? {taskId:task.id} : {stickerId:first.id, text:first.text});
        }
        case 'convert': return convert(first);
        case 'color':
          if (first) return single(t => t.color = color);
          palette[tool] = color;
          return controls();
        case 'weight':
          if (first) return single(t => t.stroke = Number(size));
          thickness[tool] = Number(size);
          return controls();
        case 'small': case 'large': return single(t => t.font = clamp((t.font || 18) + (name === 'large' ? 2 : -2),10,80));
        case 'bold': return single(t => t.bold = !t.bold);
        case 'edit': return open(first);
        case 'open': {
          const url = NBMedia.safeURL(first.text);
          if (url) window.open(url,'_blank','noopener,noreferrer');
          return;
        }
        case 'copy': return copy(items);
        case 'trash': return change(() => remove(selected));
        case 'up': case 'down':
          return change(() => {
            const rest = board.items.filter(t => !selected.has(t.id));
            board.items = name === 'up' ? [...rest,...items] : [...items,...rest];
          });
        case 'group': {
          if (items.length < 2) return;
          const group = first.group && items.every(t => t.group === first.group) ? undefined : crypto.randomUUID();
          return change(() => items.forEach(t => t.group = group));
        }
        case 'left': case 'middle': case 'top': {
          const area = bounds(items);
          return change(() => items.forEach(t => {
            if (name === 'top') t.y = area.y;
            else t.x = name === 'left' ? area.x : center(area).x - t.w/2;
          }));
        }
      }
      save();
    }

    // При смене экрана на pointerup касание может отправить click уже в новый список.
    let clickItem;
    surface.onclick = e => {
      if (clickItem && e.detail) {
        const item = clickItem;
        clickItem = null;
        return open(item);
      }
      const btn = e.target.closest('[data-act]');
      if (!btn || btn.closest('dialog')) return;
      act(btn);
      if (btn.dataset.act !== 'agent' && surface.isConnected && popup.hidden && !document.querySelector('dialog[open], .board-editing')) surface.focus({ preventScroll: true });
    };
    surface.ondragover = event => {
      if (event.dataTransfer.types.includes('Files')) event.preventDefault();
    };
    surface.ondrop = event => {
      event.preventDefault();
      const file = event.dataTransfer.files[0];
      if (file) upload(file,world(screen(event)));
    };

    function targets(items) {
      const frames = items.filter(t => t.kind === 'frame');
      return board.items.filter(t => items.includes(t) || frames.some(f => inside(f,t)));
    }
    function pick(item, toggle) {
      const remove = toggle && selected.has(item.id);
      if (!toggle && !selected.has(item.id)) selected.clear();
      for (const t of board.items) {
        if (t === item || (t.group && t.group === item.group)) {
          if (remove) selected.delete(t.id);
          else selected.add(t.id);
        }
      }
      controls();
    }
    const hit = (x,y) => lookup(document.elementFromPoint(x,y)?.closest('[data-id]')?.dataset.id);
    const attachable = item => item && !item.points && item.kind !== 'frame' ? item.id : undefined;

    function draw(g,p,end) {
      if (tool === 'pen' || tool === 'marker') {
        const [x,y] = g.points.at(-1);
        if (Math.hypot(x-p.x,y-p.y)*view.scale > 1.5 || g.points.length === 1) g.points.push([p.x,p.y]);
      } else g.points[1] = [p.x,p.y];
      const item = line(tool,g.points,itemColor(),thickness[tool]);
      if (tool === 'arrow' || tool === 'connector') {
        item.from = attachable(g.item);
        if (end !== g.item) item.to = attachable(end);
      }
      return item;
    }
    function draft(g,p,end) {
      if (thickness[tool]) return draw(g,p,end);
      const area = boxAt(g.a,p);
      const [w,h] = { frame:[390,270], text:[240,58], sticky:[182,162], comment:[36,36] }[tool] || [160,106];
      if (!g.moved || tool === 'comment') Object.assign(area, { x:g.a.x-w/2, y:g.a.y-h/2, w,h });
      const item = box(tool,area.x,area.y,Math.max(30,area.w),Math.max(30,area.h), { color: itemColor() });
      if (tool === 'comment') item.author = state.people[0];
      if (tool === 'frame') item.text = 'Фрейм ' + (board.items.filter(t => t.kind === 'frame').length + 1);
      return item;
    }
    function preview(g,p,end) {
      const item = draft(g,p,end);
      if (item.from || item.to) B.reconnect([item,item.from && g.item,item.to && end].filter(Boolean));
      g.preview?.remove();
      g.preview = B.node(item);
      g.preview.classList.add('board-draft');
      for (const [index,id] of [item.from,item.to].entries()) {
        if (!id) continue;
        const [x,y] = item.points[index];
        const point = document.createElement('i');
        point.className = 'board-anchor';
        point.style.left = x * 100 + '%';
        point.style.top = y * 100 + '%';
        g.preview.append(point);
      }
      stage.append(g.preview);
    }
    function redrawPositions() {
      B.reconnect(board.items);
      for (const t of board.items) B.position(nodes.get(t.id),t);
      outline(selected.size ? bounds(chosen()) : null,true);
      map();
    }
    function move(g,p,e) {
      let dx = p.x - g.a.x, dy = p.y - g.a.y;
      const a = g.area;
      if (prefs.snap && !e.altKey && !g.handle) {
        dx = Math.round((a.x+dx)/10)*10-a.x;
        dy = Math.round((a.y+dy)/10)*10-a.y;
      }
      const west = g.handle?.includes('w'), north = g.handle?.includes('n');
      const w = Math.max(24, a.w + (west ? -dx : dx)), h = Math.max(24, a.h + (north ? -dy : dy));
      for (const item of g.items) {
        const t = g.before.find(o => o.id === item.id);
        if (g.handle) {
          item.x = a.x + (west ? a.w-w : 0) + (t.x-a.x)*w/a.w;
          item.y = a.y + (north ? a.h-h : 0) + (t.y-a.y)*h/a.h;
          item.w = t.w*w/a.w;
          item.h = t.h*h/a.h;
        } else {
          item.x = t.x + dx;
          item.y = t.y + dy;
        }
        if (item.points && g.items.length === 1) {
          delete item.from;
          delete item.to;
        }
      }
      redrawPositions();
    }
    function erase(g,item) {
      if (!item) return;
      g.erased.add(item.id);
      nodes.get(item.id).style.opacity = '.16';
    }

    const touches = new Map();
    surface.onpointerdown = e => {
      clickItem = null;
      if (e.target.closest('button,dialog,.board-editing,.board-controls,.board-dock,.board-menu,.board-map,.board-actions')) return;
      if (e.button !== 0 && e.button !== 1) return;
      e.preventDefault();
      surface.focus({ preventScroll: true });
      popup.hidden = true;
      surface.setPointerCapture(e.pointerId);
      const pos = screen(e), a = world(pos);
      if (e.pointerType === 'touch') touches.set(e.pointerId,pos);
      if (touches.size > 1) {
        cancel();
        const [a,b] = [...touches.values()];
        gesture = { mode:'pinch', distance:Math.hypot(a.x-b.x,a.y-b.y), scale:view.scale,
          center:world({x:(a.x+b.x)/2,y:(a.y+b.y)/2}) };
        return;
      }
      const item = lookup(e.target.closest('[data-id]')?.dataset.id);
      const handle = e.target.dataset.handle;
      const pan = space || e.button === 1 || tool === 'hand';
      const mode = pan ? 'pan' : tool === 'select' ? (item || handle ? 'move' : 'marquee') : tool;
      const toggle = e.shiftKey || e.metaKey || e.ctrlKey;
      const before = mode === 'pan' || mode === 'marquee' ? null : structuredClone(board.items);
      const g = gesture = { mode, a, pos, item, handle, toggle, before, moved:false, pointerId:e.pointerId };
      if (mode === 'pan') {
        g.view = {...view};
        surface.classList.add('panning');
      } else if (mode === 'move') {
        if (item && !handle) pick(item,toggle);
        g.items = targets(chosen());
        g.area = bounds(chosen());
      } else if (mode === 'marquee') {
        if (!toggle) select([]);
      } else if (mode === 'erase') {
        g.erased = new Set();
        erase(g,item);
      } else g.points = [[a.x,a.y]];
    };
    surface.onpointermove = e => {
      const pos = screen(e);
      const p = world(pos);
      connection?.cursor(p);
      const g = gesture;
      if (!g || !surface.hasPointerCapture(e.pointerId)) return;
      if (touches.has(e.pointerId)) touches.set(e.pointerId,pos);
      if (g.mode === 'pinch') {
        const [a,b] = [...touches.values()];
        if (!a || !b) return;
        view.scale = clamp(g.scale * Math.hypot(a.x-b.x,a.y-b.y) / Math.max(g.distance,1), .05,4);
        view.x = (a.x + b.x)/2 - g.center.x * view.scale;
        view.y = (a.y + b.y)/2 - g.center.y * view.scale;
        return pan();
      }
      const dx = pos.x-g.pos.x, dy = pos.y-g.pos.y;
      if (!g.moved && Math.hypot(dx,dy) < 3) return;
      g.moved = true;
      if (g.mode === 'pan') {
        view.x = g.view.x + dx;
        view.y = g.view.y + dy;
        pan();
      } else if (g.mode === 'marquee') {
        outline(boxAt(g.a,p));
      } else if (g.mode === 'move') {
        surface.classList.add('moving');
        move(g,p,e);
      } else if (g.mode === 'erase') erase(g,hit(e.clientX,e.clientY));
      else preview(g,p,hit(e.clientX,e.clientY));
    };

    function cancel() {
      if (!gesture) return;
      gesture.preview?.remove();
      if (gesture.before) board.items = gesture.before;
      gesture = null;
      surface.classList.remove('panning','moving');
      paint();
    }
    surface.onpointercancel = e => { touches.delete(e.pointerId); cancel(); };
    surface.onlostpointercapture = e => {
      touches.delete(e.pointerId);
      if (gesture?.pointerId === e.pointerId) cancel();
    };
    surface.onpointerup = e => {
      touches.delete(e.pointerId);
      if (!gesture || !surface.hasPointerCapture(e.pointerId)) return;
      const g = gesture;
      gesture = null;
      surface.classList.remove('panning','moving');
      const p = world(screen(e));
      g.preview?.remove();
      if (g.mode === 'pan' || g.mode === 'pinch') return save();
      if (g.mode === 'marquee') {
        const area = boxAt(g.a,p);
        if (g.moved) for (const item of board.items) if (inside(area,item)) selected.add(item.id);
        controls();
        return;
      }
      if (g.mode === 'move') {
        if (g.moved && g.items.length) record(g.before);
        else if (!g.toggle && !g.handle && ['comment','task','note','file'].includes(g.item?.kind)) clickItem = g.item;
        return;
      }
      if (g.mode === 'erase') {
        if (g.erased.size) {
          remove(g.erased);
          record(g.before);
        }
        return;
      }
      const item = draft(g,p,hit(e.clientX,e.clientY));
      if (['sticky','text','comment'].includes(tool)) return dialog(item,true);
      if (['arrow','connector'].includes(tool) && !g.moved) return;
      if (tool === 'pen' || tool === 'marker') {
        board.items.push(item);
        record(g.before);
      } else insert(item);
    };
    surface.ondblclick = e => {
      if (tool !== 'select' || e.target.closest('button,dialog,.board-editing')) return;
      const item = hit(e.clientX,e.clientY);
      if (item) open(item);
      else {
        const p = world(screen(e));
        editText(box('text',p.x,p.y-12,240,58),true);
      }
    };
    surface.onwheel = e => {
      if (e.target.closest('dialog,.board-editing,.board-menu,.board-dock,.board-inspector')) return;
      e.preventDefault();
      if (e.ctrlKey || e.metaKey || Math.abs(e.deltaY) >= 80 && !e.deltaX) zoom(view.scale * Math.exp(-e.deltaY*.002),screen(e));
      else {
        view.x -= e.deltaX;
        view.y -= e.deltaY;
        pan();
      }
      save();
    };
    mini.onpointerdown = event => {
      if (event.button !== 0 || !event.isPrimary) return;
      const transform = mini.getScreenCTM().inverse();
      const move = e => {
        const point = new DOMPoint(e.clientX,e.clientY).matrixTransform(transform);
        focus({x:point.x,y:point.y,w:0,h:0},view.scale);
      };
      mini.setPointerCapture(event.pointerId);
      mini.onpointermove = move;
      mini.onlostpointercapture = () => {
        mini.onpointermove = null;
        save();
      };
      move(event);
    };

    function keydown(e) {
      if (!surface.isConnected || !surface.contains(e.target) && e.target !== root || e.target.closest('dialog,textarea')) return;
      if (e.key === 'Escape') {
        cancel();
        popup.hidden = true;
        choose('select');
        surface.focus();
        return;
      }
      if (!popup.hidden && e.target.closest('.board-menu')) {
        const options = [...popup.children];
        if (['ArrowUp','ArrowDown'].includes(e.key)) {
          e.preventDefault();
          const i = options.indexOf(e.target);
          options.at((i+(e.key === 'ArrowDown' ? 1 : -1)) % options.length).focus();
        }
        return;
      }
      if (e.target.closest('button') && ['Enter',' '].includes(e.key)) return;
      if (gesture || !prefs.shortcuts && e.key !== 'Enter') return;
      const command = e.metaKey || e.ctrlKey;
      const items = chosen();
      const dir = { ArrowLeft: [-1,0], ArrowRight:[1,0], ArrowUp:[0,-1], ArrowDown:[0,1] }[e.key];
      if (dir && e.target === mini) {
        e.preventDefault();
        view.x -= dir[0] * surface.clientWidth / 4;
        view.y -= dir[1] * surface.clientHeight / 4;
        pan();
        save();
        return;
      }
      if (command) {
        if (!['KeyZ','KeyY','KeyA','KeyG','KeyD','KeyC','KeyV'].includes(e.code)) return;
        if (e.code === 'KeyV' && !clipboard.length) return;
        e.preventDefault();
        if (e.code === 'KeyZ') act(el(e.shiftKey ? '[data-act=redo]' : '[data-act=undo]'));
        if (e.code === 'KeyY') travel(stack.future, stack.past);
        if (e.code === 'KeyA') select(board.items);
        if (e.code === 'KeyG' && items.length > 1) act(el('[data-act=group]'));
        if (e.code === 'KeyC') clipboard = structuredClone(items);
        if (e.code === 'KeyV') copy(clipboard);
        if (e.code === 'KeyD') copy(items);
      } else if (dir && items.length) {
        e.preventDefault();
        const step = e.shiftKey ? 10 : 1;
        change(() => targets(items).forEach(t => {
          t.x += dir[0]*step;
          t.y += dir[1]*step;
        }));
      } else if (['Delete','Backspace'].includes(e.key) && items.length) {
        e.preventDefault();
        change(() => remove(selected));
      } else if (e.key === 'Enter') {
        // Иначе это же нажатие сработает на кнопке, получившей фокус после перехода.
        e.preventDefault();
        if (e.altKey) inspector.querySelector('button')?.focus();
        else if (items.length === 1) open(items[0]);
      } else if (e.key === ' ') {
        e.preventDefault();
        space = true;
      } else if (e.code === 'KeyI') upload();
      else if (e.key === '1' && items.length) act(el('[data-act=selection]'));
      else if (['+','-','=','0'].includes(e.key)) act(el('[data-act=' + (e.key === '0' ? 'fit' : e.key === '-' ? 'minus' : 'plus') + ']'));
      else {
        const entry = tools.find(([, ,key]) => e.code === 'Key' + key);
        if (entry) choose(entry[0]);
      }
    }
    const events = new AbortController();
    const { signal } = events;
    root.addEventListener('keydown',keydown,{signal});
    window.addEventListener('keyup', e => { if (e.key === ' ') space = false; },{signal});
    window.addEventListener('blur', () => space = false, {signal});
    document.addEventListener('pointerdown', e => {
      if (!surface.contains(e.target)) popup.hidden = true;
    },{signal});

    function startViewer() {
      const id = crypto.randomUUID();
      const channel = new BroadcastChannel(id);
      const url = new URL(location.href);
      url.hash = 'board-view=' + id;
      window.open(url.href,'_blank','noopener');
      connection?.close();
      connection = share(channel, surface, false, view);
      notice('Режим просмотра в другом окне этого браузера');
    }
    connection?.attach(surface,view);
    choose('select');
    paint();
    const focusItem = lookup(B.takeFocus());
    if (focusItem) {
      select([focusItem]);
      fit([focusItem]);
    } else if (!view.width) fit();
    const observer = new ResizeObserver(() => {
      if (!surface.isConnected) {
        events.abort();
        observer.disconnect();
        if (state.view !== 'board') {
          connection?.close();
          connection = null;
        }
        return;
      }
      if (view.width && (surface.clientWidth !== view.width || surface.clientHeight !== view.height)) fit();
      view.width = surface.clientWidth;
      view.height = surface.clientHeight;
      save();
    });
    observer.observe(surface);
  };

  function share(channel, surface, viewing, view) {
    let cursor, hide;
    function attach(target, viewport) {
      surface = target;
      view = viewport;
      cursor = target.querySelector('.board-pointer');
    }
    attach(surface,view);
    const send = () => {
      if (viewing) return;
      const { tasks, notes, media, canvas, prefs } = NB.state;
      const items = canvas.items;
      channel.postMessage({
        items, prefs, tasks:tasks.filter(t => items.some(o => o.task === t.id)),
        notes:notes.filter(n => items.some(o => o.note === n.id)).map(({id,title}) => ({id,title})),
        media:Object.fromEntries(items.filter(t => t.file && media?.[t.file]).map(t => [t.file,media[t.file]]))
      });
    };
    channel.onmessage = ({data}) => {
      if (data.ready && !viewing) return send();
      if (data.point) {
        cursor.hidden = false;
        cursor.style.transform = `translate(${data.point.x*view.scale+view.x}px,${data.point.y*view.scale+view.y}px)`;
        clearTimeout(hide);
        hide = setTimeout(() => cursor.hidden = true,2400);
      } else if (viewing && data.items) {
        const { items, tasks, notes, prefs, media } = data;
        Object.assign(NB.state,{
          tasks, notes, prefs, media, canvas:{items},
          archivedNotes:[], trashedNotes:[], archivedTasks:[], trashedTasks:[]
        });
        NBSettings.apply(prefs);
        const stage = surface.querySelector('.board-stage');
        stage.replaceChildren(...items.map(B.node));
        surface.querySelector(':scope > strong').textContent = 'Локальный просмотр';
        const area = bounds(items);
        view.scale = Math.min((innerWidth-72)/area.w,(innerHeight-130)/area.h,1.35);
        view.x = innerWidth/2 - center(area).x*view.scale;
        view.y = innerHeight/2 - center(area).y*view.scale;
        stage.style.transform = `translate(${view.x}px,${view.y}px) scale(${view.scale})`;
      } else if (data.closed) {
        cursor.hidden = true;
        if (viewing) surface.querySelector(':scope > strong').textContent = 'Просмотр завершён';
      }
    };
    function close() {
      channel.postMessage({closed:true});
      channel.close();
      cursor.hidden = true;
      window.removeEventListener('pagehide',close);
    }
    window.addEventListener('pagehide',close);
    return { attach, send, close, cursor:point => channel.postMessage({point}) };
  }

  B.viewer = () => {
    const id = location.hash.match(/^#board-view=([0-9a-f-]{36})$/)?.[1];
    if (!id) return false;
    const channel = new BroadcastChannel(id);
    document.body.innerHTML = `<main class="canvas board-palette grid board-viewer">
      <div class="board-stage"></div>
      <strong>Ожидание доски…</strong>
      <div class="board-pointer" hidden>${icon('select',22)}<span>Редактор</span></div>
    </main>`;
    const view = { x:0, y:0, scale:1 };
    const surface = document.querySelector('.canvas');
    const viewer = share(channel,surface,true,view);
    surface.onpointermove = e => viewer.cursor({x:(e.clientX-view.x)/view.scale, y:(e.clientY-view.y)/view.scale});
    document.addEventListener('keydown',e => {
      if (e.metaKey || e.ctrlKey) e.stopPropagation();
    },true);
    window.onresize = () => channel.postMessage({ready:true});
    channel.postMessage({ready:true});
    return true;
  };
})();
