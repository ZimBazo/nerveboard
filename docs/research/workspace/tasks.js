(() => {
  const labels = { backlog: 'Бэклог', todo: 'К выполнению', doing: 'В работе', done: 'Готово' };
  const modes = { kanban: 'Канбан', list: 'Список', roadmap: 'Дорожная карта' };
  const sheet = document.getElementById('task-sheet');
  let filter = '', ownerFilter = null, tagFilter = '';
  // Смена пространства перезагружает страницу. Выбор остаётся только в этой вкладке.
  let lastTask, clearTrace;
  const priorities = { high: 'Высокий', medium: 'Средний', low: 'Низкий', none: 'Без приоритета' };
  const grouping = { status: 'По статусу', assignee: 'По исполнителю', priority: 'По приоритету' };

  function seed([alina, boris]) {
    return [
      ['Собрать примеры обложек для открытой библиотеки', 'backlog'],
      ['Сверить тексты писем', 'backlog', alina, '', '2027-01-18'],
      ['Подготовить каталог работ', 'todo', boris, '2026-12-31', '2027-01-13',
        'Собрать зимнюю подборку в один PDF. Оставить два варианта обложки и проверить порядок разворотов перед показом.'],
      ['Согласовать дату показа', 'todo', alina, '2026-12-29', '2027-01-06'],
      ['Написать короткие подписи к фотографиям для весеннего выпуска', 'doing', alina, '2026-12-22', '2026-12-30',
        'Уточнить у авторов место и год съёмки. Уложить каждую подпись в две строки под фотографией.'],
      ['Проверить печатную пробу', 'doing', boris, '2026-12-24', '2027-01-03'],
      ['Отобрать фотографии', 'done', boris, '2026-12-16', '2026-12-23'],
      ['Выбрать формат издания', 'done', alina, '2026-12-12', '2026-12-18']
    ].map(([title, status, assignee = '', start = '', due = '', description = ''], i) => ({
      id: 'ЗАП-' + (i + 1), title, status, assignee, start, due, description,
      priority: ['none','low','high','medium','high','medium','none','none'][i],
      tags: [['Референсы'], [], ['Каталог'], ['Показ'], ['Тексты'], ['Печать'], ['Фото'], ['Печать']][i],
      parent: '', depends: [[], [], ['ЗАП-5', 'ЗАП-7'], ['ЗАП-8'], ['ЗАП-7'], [], [], []][i]
    }));
  }
  function statusIcon(status) {
    return `<span class="nb-status ${status}" aria-label="${labels[status]}" role="img" title="${labels[status]}">
      ${status === 'done' ? NB.icon('check', 12) : ''}</span>`;
  }
  function options(items, value) {
    return Object.entries(items).map(([key, label]) =>
      `<option value="${NB.esc(key)}" ${key === value ? 'selected' : ''}>${NB.esc(label)}</option>`
    ).join('');
  }
  function record(task, action, source = '', changes) {
    (task.history ??= []).unshift({at:Date.now(), author:NB.state.people[0], source, action, changes});
  }
  function recordCreation(task, source, tasks = NB.state.tasks) {
    record(task, 'Задача создана', source);
    const parent = task.parent && tasks.find(t => t.id === task.parent);
    if (parent) record(parent, 'Добавлена подзадача ' + task.id, source);
  }
  function update(task, values, source = '') {
    const changes = [];
    for (const [key, after] of Object.entries(values)) {
      const before = task[key] ?? '';
      if (JSON.stringify(before) === JSON.stringify(after)) continue;
      changes.push({key, before, after});
      task[key] = after;
    }
    if (!changes.length) return false;
    // После предложения помощника пользователь может переписать черновик.
    if (typeof source === 'object') {
      source = changes.some(({key, after}) => source[key] === after) ? 'NervBot' : '';
    }
    record(task, 'Задача изменена', source, changes);
    return true;
  }
  function open(id, onReturn) {
    lastTask = id;
    NBPrism(document.querySelector(`.task-kanban .task-row[data-task="${id}"]`));
    document.querySelector('.task-locator')?.replaceChildren();
    sheet.returnValue = '';
    sheet.onclose = () => {
      if (sheet.open) return;
      sheet.onclose = null;
      if (onReturn && sheet.returnValue !== 'navigate') return onReturn();
      const root = document.getElementById('content');
      if (NB.state.view === 'tasks' && !root.querySelector('.task-trace')) showLastTask(root);
    };
    NBTaskSheet(NB.state.tasks.find(task => task.id === id), {focusAfterSave:!onReturn});
  }
  function create(callback, title = '', status = NB.state.prefs.status, fields = {}) {
    const { state } = NB;
    const assignee = state.mine || state.prefs.assign ? state.people[0] : '';
    sheet.onclose = null;
    NBTaskSheet({ id: 'ЗАП-' + state.nextTask, title, status, assignee,
      parent: '', tags: [], depends: [], priority: 'none', ...fields }, {onCreate(id) {
        lastTask = id;
        callback?.(id);
      }});
  }

  window.NBTasks = {
    seed, modes, statusIcon, labels, priorities, options, open, create, render, switchMode,
    record, recordCreation, update,
    captureView(root) {
      const { mode, group, scale, people } = NB.state;
      const toolbar = root.querySelector('.task-toolbar');
      return {
        mode, group, scale, filter, ownerFilter, tagFilter, lastTask,
        own: ownerFilter === people[0],
        rowsTop: root.scrollTop > toolbar.offsetTop ? toolbar.offsetTop + toolbar.offsetHeight - root.scrollTop : null,
        left: root.querySelector('.task-roadmap')?.scrollLeft || 0
      };
    },
    restoreView(view) {
      const { mode, group, scale } = view;
      Object.assign(NB.state, { mode, group, scale });
      filter = view.filter;
      ownerFilter = view.own ? NB.state.people[0] : view.ownerFilter;
      tagFilter = view.tagFilter;
      lastTask = NB.state.tasks.some(t => t.id === view.lastTask) ? view.lastTask : null;
    },
    returnToTask(root, view) {
      const map = root.querySelector('.task-roadmap');
      if (map) map.scrollLeft = view.left;
      // «Показать задачу» может занять отдельную строку над списком.
      const toolbar = root.querySelector('.task-toolbar');
      function alignRows() {
        if (view.rowsTop != null) root.scrollTop = toolbar.offsetTop + toolbar.offsetHeight - view.rowsTop;
      }
      alignRows();
      const target = showLastTask(root);
      alignRows();
      if (!target) return;
      // Пользователь мог прокрутить список дальше выбранной задачи.
      const bounds = root.getBoundingClientRect();
      const rect = target.getBoundingClientRect();
      if (rect.top >= bounds.top - 1 && rect.bottom <= bounds.bottom + 1) return target;
    },
    renameAssignee(previous, name) {
      const { tasks, archivedTasks, trashedTasks } = NB.state;
      if (ownerFilter === previous) ownerFilter = name;
      for (const task of [...tasks, ...archivedTasks, ...trashedTasks]) {
        if (task.assignee === previous) update(task, {assignee:name}, 'Профиль');
      }
    },
    resetFilter(status = '') {
      filter = status;
      ownerFilter = null;
      tagFilter = '';
    }
  };

  function switchMode(root, mode) {
    const changed = mode !== NB.state.mode;
    const source = changed && lastTask && currentPosition(root);
    if (changed) {
      NB.state.mode = mode;
      NB.save();
      render(root);
    }
    root.querySelector('.task-toolbar [aria-pressed=true]').focus();
    if (changed) showLastTask(root, source);
  }

  function taskPosition(root, row) {
    const view = root.getBoundingClientRect();
    const bar = row.querySelector('.period');
    const box = (bar || row).getBoundingClientRect();
    // В масштабе дней и недель подпись слева может закрывать часть полосы.
    const label = row.querySelector('.track-label')?.getBoundingClientRect();
    const left = bar && label.bottom > box.top ? label.right : view.left;
    const visible = (!bar || box.left >= left - 1 && box.left + Math.min(box.width, view.right - left) <= view.right + 1) &&
      box.top >= view.top - 1 && box.top + Math.min(box.height, view.height) <= view.bottom + 1;
    const pad = bar ? 5 : 0;
    const x1 = Math.max(left, box.left - pad);
    const y1 = Math.max(view.top, box.top - pad);
    const frame = new DOMRect(x1, y1, Math.min(view.right, box.right + pad) - x1,
      Math.min(view.bottom, box.bottom + pad) - y1);
    const number = row.querySelector('.task-id, .period > span:first-child')?.getBoundingClientRect();
    let x, y;
    if (number?.width) {
      x = number.left;
      y = number.top + number.height / 2;
    } else if (bar) {
      x = box.right + 16;
      y = box.top + box.height / 2;
    } else {
      const lane = row.querySelector('.task-track').getBoundingClientRect();
      x = Math.max(lane.left, label.bottom > lane.top ? label.right : view.left) + 12;
      y = lane.top + lane.height / 2;
    }
    return { view, box, left, frame, visible, x, y, number };
  }

  function currentPosition(root) {
    const trace = root.querySelector('.task-trace');
    if (trace) {
      const stamp = trace.firstChild.getBoundingClientRect();
      return { frame: trace.getBoundingClientRect(), x: stamp.left, y: stamp.top + stamp.height / 2 };
    }
    const row = root.querySelector(`.task-row[data-task="${lastTask}"]`);
    if (!row) return;
    const source = taskPosition(root, row);
    if (source.visible) return source;
  }

  function showLastTask(root, source) {
    const task = NB.state.tasks.find(t => t.id === lastTask);
    if (!task) return;
    const row = root.querySelector(`.task-row[data-task="${task.id}"]`);
    const locator = root.querySelector('.task-locator');
    if (!row) {
      locator.textContent = task.id + (NB.state.mine && task.assignee !== NB.state.people[0] ?
        ' не назначена вам' : ' скрыта фильтром');
      return root.querySelector('.task-summary');
    }
    const target = taskPosition(root, row);
    if (target.visible) {
      highlightTask(root, row, task, target, source);
      return row;
    }
    const reveal = document.createElement('button');
    reveal.innerHTML = NB.icon('expand', 14) + 'Показать ' + NB.esc(task.id);
    locator.replaceChildren(reveal);
    reveal.onclick = () => {
      locator.replaceChildren();
      row.focus({ preventScroll: true });
      const { box, view, left } = taskPosition(root, row);
      root.scrollTop += box.top - view.top - Math.max(0, (view.height - box.height) / 2);
      const map = root.querySelector('.task-roadmap');
      if (map) map.scrollLeft += box.left - left - Math.max(0, (view.right - left - box.width) / 2);
      highlightTask(root, row, task, taskPosition(root, row));
    };
    return reveal;
  }

  function highlightTask(root, row, task, target, source) {
    clearTrace?.();
    const { frame, view, y } = target;
    const trace = document.createElement('div');
    trace.className = 'task-trace ' + task.status;
    trace.classList.toggle('numbered', !!target.number?.width);
    trace.setAttribute('aria-hidden', 'true');
    const stamp = document.createElement('span');
    stamp.textContent = task.id;
    trace.append(stamp);
    root.append(trace);
    const width = stamp.offsetWidth;
    const x = target.x + width <= view.right - 8 ? target.x : Math.max(view.left + 8, frame.left - width - 12);
    Object.assign(trace.style, {
      left: frame.left + 'px', top: frame.top + 'px', width: frame.width + 'px', height: frame.height + 'px'
    });
    stamp.style.left = x - frame.left + 'px';
    stamp.style.top = y - frame.top + 'px';
    if (source && document.documentElement.dataset.motion === 'on') {
      trace.classList.add('travel');
      trace.style.setProperty('--from-x', source.frame.left - frame.left + 'px');
      trace.style.setProperty('--from-y', source.frame.top - frame.top + 'px');
      trace.style.setProperty('--from-w', source.frame.width + 'px');
      trace.style.setProperty('--from-h', source.frame.height + 'px');
      stamp.style.setProperty('--shift-x', source.x - source.frame.left - (x - frame.left) + 'px');
      stamp.style.setProperty('--shift-y', source.y - source.frame.top - (y - frame.top) + 'px');
    }
    row.classList.add('traced');
    const events = new AbortController();
    function clear() {
      clearTimeout(timer);
      events.abort();
      trace.remove();
      row.classList.remove('traced');
      clearTrace = null;
    }
    clearTrace = clear;
    const timer = setTimeout(clear, 1800);
    const scroll = root.scrollTop;
    const map = root.querySelector('.task-roadmap');
    const offset = map?.scrollLeft;
    for (const type of ['scroll', 'resize', 'pointerdown', 'keydown', 'beforetoggle']) {
      window.addEventListener(type, event => {
        if (type === 'scroll' && root.scrollTop === scroll && map?.scrollLeft === offset) return;
        if (event.target.closest?.('[data-mode]')) return;
        clear();
      }, { capture: true, signal: events.signal });
    }
  }

  function blockers(task) {
    if (task.status === 'done') return [];
    return NB.state.tasks.filter(t => t.status !== 'done' && task.depends.includes(t.id));
  }
  function render(root, moved) {
    clearTrace?.();
    const { state, icon, action, avatar, esc } = NB;
    const all = state.mine ? state.tasks.filter(t => t.assignee === state.people[0]) : state.tasks;
    const selected = all.filter(t => (ownerFilter == null || t.assignee === ownerFilter) && (!tagFilter || t.tags.includes(tagFilter)));
    const tasks = filter ? selected.filter(t => filter === t.status) : selected;
    const selection = [ownerFilter === null ? '' : ownerFilter || 'Без исполнителя', tagFilter].filter(Boolean).join(' · ');
    const empty = !tasks.length && (filter || selection);
    const today = localDay();
    const by = state.mine && state.group === 'assignee' ? 'status' : state.group || 'status';
    const groups = by === 'assignee' ? Object.fromEntries([...state.people, ''].map(name => [name, name || 'Без исполнителя'])) :
      by === 'priority' ? priorities : labels;
    const visible = by === 'status' && filter ? [filter] : Object.keys(groups);
    function line(task, kanban) {
      const draggable = kanban && visible.length > 1;
      const name = task.assignee;
      const owner = name ? `<span class="task-owner nb-clip" title="${esc(name)}" aria-label="${esc(name)}">${esc(name.split(' ')[0])}</span>` : '';
      const waiting = blockers(task);
      const children = state.tasks.filter(t => t.parent === task.id);
      const completed = children.filter(t => t.status === 'done').length;
      const move = 'В соседнюю колонку · Alt + ← или →';
      const due = task.due && Date.parse(task.due);
      const late = due && due < today && task.status !== 'done';
      const row = `<button class="task-row ${task.status}" data-task="${task.id}" ${draggable ?
        `draggable="true" aria-description="${move}" aria-keyshortcuts="Alt+ArrowLeft Alt+ArrowRight"` : ''}>
        ${statusIcon(task.status)}<span class="task-id">${task.id}${draggable ?
          `<span title="${move}">${icon('grip',14)}</span>` : ''}</span>
        <span class="task-title"><span class="task-name">${esc(task.title)}</span>
          ${task.tags.length || task.priority !== 'none' || task.parent || !kanban && task.depends.length ?
            `<span class="task-meta">
              ${task.priority !== 'none' ? `<small class="priority-${task.priority}">${priorities[task.priority]}</small>` : ''}
              ${task.tags.map(tag => `<small>${esc(tag)}</small>`).join('')}
              ${task.parent ? `<small>↳ ${task.parent}</small>` : ''}
              ${!kanban && task.depends.length && !waiting.length ? `<small>${icon('link',12)} ${task.depends.length}</small>` : ''}
            </span>` : ''}
          ${waiting.length ? `<small class="task-wait" title="${esc(waiting.map(t => t.title).join(' · '))}">${icon('lock',13)}Ждёт ${waiting.map(t => t.id).join(', ')}</small>` : ''}
          ${children.length ? `<small class="task-children"><progress max="${children.length}" value="${completed}" aria-label="Готово подзадач"></progress>${completed} из ${children.length}</small>` : ''}
        </span>
        <span class="task-date${late ? ' late' : ''}" title="${periodText(task, true)}">
          ${late ? `<span aria-label="Срок прошёл">!</span>` : !kanban && due ? icon('calendar',14) : ''}
          ${!task.due ? 'Без срока' : due === today ? 'Сегодня' : due === today + 86400000 ? 'Завтра' : date(task.due)}
        </span>
        ${kanban ? owner : avatar(name)}
      </button>`;
      if (!kanban) return row;
      const count = NBFocus.related(task).length;
      const hint = 'Показать связи' + (state.prefs.shortcuts ? ' · удерживайте G над задачей' : '');
      return `<div class="task-unit">${row}
        <button data-links="${task.id}" title="${hint}" aria-label="Связи задачи ${task.id} · ${count}">
          ${icon('link', 13)}${count}
        </button>
      </div>`;
    }
    function group(value) {
      const rows = tasks.filter(t => t[by] === value);
      const status = by === 'status' ? value : filter || state.prefs.status;
      const marker = by === 'status' ? statusIcon(value) : by === 'assignee' ? avatar(value) : '';
      const createAttrs = `data-create="${status}" data-group="${esc(value)}"`;
      const changed = moved && (moved.from === value || moved.to === value);
      return `<section class="task-group ${status}" data-status="${status}" data-group="${esc(value)}">
        <h3>${marker}<span class="nb-clip">${esc(groups[value])}</span><small${changed ? ' class="recount"' : ''}>${rows.length}</small>
          ${action('plus', 'Добавить в «' + groups[value] + '»', createAttrs)}
        </h3>
        ${rows.map(t => line(t, state.mode === 'kanban')).join('')}
        ${rows.length ? '' : `<button class="empty-task" ${createAttrs}>${icon('plus')}Добавить задачу</button>`}
      </section>`;
    }
    root.innerHTML = `
      <header class="task-overview">
        <h1>${state.mine ? 'Мои задачи' : esc(state.project)}</h1>
        ${progress(selected, all, by === 'status' && (moved?.from === 'done' || moved?.to === 'done'))}
        <button class="nb-primary" data-create="${filter || state.prefs.status}" aria-label="Новая задача">${icon('plus', 15)}<span>Новая задача</span></button>
      </header>
      <div class="task-toolbar">
        <div>${Object.entries(modes).map(([key, text]) =>
          `<button data-mode="${key}" aria-pressed="${state.mode === key}">${icon(key, 15)}${text}</button>`).join('')}
        </div>
        <output class="task-locator"></output>
        ${state.mode === 'roadmap' ? `<select aria-label="Масштаб времени" data-scale>
          ${options({fit:'Весь период',week:'Недели',day:'Дни'}, state.scale || 'fit')}</select>` :
          `<select aria-label="Группировка" data-sort>${options(state.mine ? {status:grouping.status,priority:grouping.priority} : grouping, by)}</select>`}
      </div>
      ${selection || empty ? `<div class="task-selection">
        <span>${esc(selection)}${empty ? (selection ? ' · ' : '') + 'Нет подходящих задач' : ''}</span>
        <button data-clear-filters>${icon('close',14)}Сбросить фильтры</button>
      </div>` : ''}
      <div class="task-${state.mode}" data-grouping="${by}">
        ${empty ? '' : state.mode === 'roadmap' ? roadmap(tasks) : visible.map(group).join('')}
      </div>`;
    const toolbar = root.querySelector('.task-toolbar');
    toolbar.querySelector('select').onchange = event => {
      state[state.mode === 'roadmap' ? 'scale' : 'group'] = event.target.value;
      NB.save();
      render(root);
      root.querySelector('.task-toolbar select').focus();
      showLastTask(root);
    };
    bindFilter(root, () => {
      render(root);
      root.querySelector('.task-summary').focus();
      showLastTask(root);
    });
    if (state.mode === 'roadmap' && tasks.length) {
      if (state.prefs.preview) bindPreview(root, tasks);
      bindSchedule(root, tasks, moved);
    }
    toolbar.querySelectorAll('[data-mode]').forEach(button => {
      button.onclick = () => switchMode(root, button.dataset.mode);
    });
    root.querySelectorAll('[data-create]').forEach(button => {
      button.onclick = () => {
        const {create: status, group} = button.dataset;
        const fields = {};
        if (ownerFilter !== null) fields.assignee = ownerFilter;
        if (tagFilter) fields.tags = [tagFilter];
        if (group != null) fields[by] = group;
        create(null, '', status, fields);
      };
    });
    root.querySelectorAll('[data-links]').forEach(button => {
      button.onclick = () => NBFocus.show(tasks.find(t => t.id === button.dataset.links), button.previousElementSibling);
    });
    root.querySelectorAll('[data-task]').forEach(button => {
      button.onclick = event => {
        open(button.dataset.task);
        if (event.target.closest('[data-set-dates]')) sheet.querySelector('[name=start]').focus();
      };
    });
    if (state.mode === 'kanban') {
      bindKanban(root, tasks, by, groups, line);
      // У демо есть образец до первого выбора. Фильтр не меняет выбор пользователя.
      const card = lastTask ? root.querySelector(`.task-row[data-task="${lastTask}"]`) :
        state.demo ? root.querySelector('.task-row.doing') : null;
      NBPrism(card);
    } else NBPrism(null);
  }

  function bindKanban(root, tasks, by, groups, line) {
    let dragged;
    const slot = document.createElement('div');
    slot.className = 'task-slot';
    slot.setAttribute('aria-hidden', 'true');
    function clearSlot() {
      slot.parentElement?.classList.remove('accept');
      slot.remove();
    }
    function move(id, to) {
      const task = tasks.find(t => t.id === id);
      const from = task[by];
      update(task, { [by]:to }, 'Канбан');
      lastTask = id;
      NBStudio.notify(task, groups[to]);
      const saved = NB.save(true);
      if (!saved) previousWidths = null;
      render(root, saved ? { from, to } : null);
      const row = root.querySelector(`[data-task="${id}"]`);
      if (saved) row?.classList.add('landed');
      (row || root.querySelector('.task-summary')).focus();
      if (!row) showLastTask(root);
    }
    const columns = [...root.querySelectorAll('.task-kanban .task-group')];
    for (const button of root.querySelectorAll('.task-row[draggable]')) {
      button.onkeydown = event => {
        if (!event.altKey || !['ArrowLeft','ArrowRight'].includes(event.key)) return;
        event.preventDefault();
        const current = columns.indexOf(button.closest('.task-group'));
        const next = columns[current + (event.key === 'ArrowRight' ? 1 : -1)];
        if (next) move(button.dataset.task, next.dataset.group);
      };
      button.ondragstart = event => {
        dragged = button;
        event.dataTransfer.effectAllowed = 'move';
        event.dataTransfer.setData('application/x-nb-task', button.dataset.task);
        slot.textContent = button.dataset.task;
        requestAnimationFrame(() => dragged?.classList.add('dragging'));
      };
      button.ondragend = () => {
        button.classList.remove('dragging');
        clearSlot();
        dragged = null;
      };
    }
    for (const column of columns) {
      column.ondragenter = column.ondragover = event => {
        if (!dragged || column.contains(dragged)) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = 'move';
        if (slot.parentElement === column) return;
        clearSlot();
        // После смены группы порядок остаётся общим для списка и канбана.
        const index = tasks.findIndex(t => t.id === dragged.dataset.task);
        const before = tasks.slice(0, index).filter(t => t[by] === column.dataset.group).length;
        const units = column.querySelectorAll('.task-unit');
        // Итоговая высота зависит от переноса меток и смены приоритета.
        column.insertAdjacentHTML('beforeend', line({ ...tasks[index], [by]: column.dataset.group }, true));
        const preview = column.lastElementChild;
        slot.style.height = preview.firstElementChild.getBoundingClientRect().height + 'px';
        preview.remove();
        column.classList.add('accept');
        column.insertBefore(slot, units[before] || null);
      };
      column.ondragleave = event => {
        if (slot.parentElement === column && !column.contains(event.relatedTarget)) clearSlot();
      };
      column.ondrop = event => {
        event.preventDefault();
        const id = event.dataTransfer.getData('application/x-nb-task');
        if (dragged?.dataset.task !== id || slot.parentElement !== column) return;
        move(id, column.dataset.group);
      };
    }
  }
  function date(value) {
    return new Date(value).toLocaleDateString('ru', { timeZone: 'UTC', day: 'numeric', month: 'short' });
  }
  function localDay() {
    const now = new Date();
    return Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  }
  let previousWidths;
  function progress(tasks, all, recount) {
    const counts = { '': tasks.length, backlog: 0, todo: 0, doing: 0, done: 0 };
    for (const task of tasks) counts[task.status]++;
    const widths = {};
    const segments = Object.keys(labels).reverse().map(status => {
      const width = widths[status] = tasks.length ? 100 * counts[status] / tasks.length : 0;
      const before = previousWidths?.[status] ?? width;
      return `<i class="${status}" style="width:${width}%;--before:${before}%"></i>`;
    }).join('');
    previousWidths = widths;
    const label = filter ? labels[filter] : 'Все статусы';
    const owners = new Set([...NB.state.people, ownerFilter].filter(Boolean));
    const tags = [...new Set([...all.flatMap(task => task.tags),tagFilter].filter(Boolean))].sort((a,b) => a.localeCompare(b, 'ru'));
    const choices = (values, current) => options(Object.fromEntries([...values].map(v => [v, v])), current);
    return `
      <button class="task-summary" popovertarget="task-filter" title="Фильтры задач · ${label}"
        aria-label="Фильтры задач. ${label}. Готово ${counts.done} из ${tasks.length}">
        ${filter ? statusIcon(filter) + label + ' · ' + counts[filter] :
          `<span${recount ? ' class="done-count"' : ''}>Готово ${counts.done} из ${tasks.length}</span>`}
        <span class="task-meter" aria-hidden="true">${segments}</span>
        ${NB.icon('filter', 15)}
      </button>
      <div id="task-filter" popover role="group" aria-label="Фильтры задач">
        ${Object.entries({ '': 'Все статусы', ...labels }).map(([key, name]) => `
          <button data-filter="${key}" aria-pressed="${key === filter}">
            ${key ? statusIcon(key) : NB.icon('list', 14)}${name}
            <span>${counts[key]}</span>${NB.icon('check', 14)}
          </button>`).join('')}
        ${!NB.state.mine || tags.length ? `<form>
          ${NB.state.mine ? '' : `<label>Исполнитель<select name="owner">
            <option>Все</option><option value="" ${ownerFilter === '' ? 'selected' : ''}>Без исполнителя</option>
            ${choices(owners, ownerFilter)}</select></label>`}
          ${tags.length ? `<label>Метка<select name="tag">
            <option value="">Все</option>${choices(tags, tagFilter)}</select></label>` : ''}
          <button type="submit">Применить</button>
        </form>` : ''}
      </div>`;
  }

  function bindFilter(root, select) {
    const trigger = root.querySelector('.task-summary');
    const popup = root.querySelector('#task-filter');
    const options = [...popup.querySelectorAll('[data-filter]')];
    const form = popup.querySelector('form');
    let controller;
    popup.onbeforetoggle = event => {
      controller?.abort();
      if (event.newState !== 'open') return;
      form?.reset();
      const place = () => {
        const anchor = trigger.getBoundingClientRect();
        if (anchor.bottom < root.getBoundingClientRect().top) {
          popup.hidePopover();
          return;
        }
        const top = Math.max(8, Math.min(anchor.bottom + 6, innerHeight - 110));
        popup.style.right = Math.max(8, Math.min(innerWidth - 232, innerWidth - anchor.right)) + 'px';
        popup.style.top = top + 'px';
        popup.style.maxHeight = innerHeight - top - 8 + 'px';
      };
      place();
      controller = new AbortController();
      window.addEventListener('resize', place, { signal: controller.signal });
      root.addEventListener('scroll', place, { signal: controller.signal });
    };
    const current = popup.querySelector('[aria-pressed=true]');
    current.autofocus = true;
    trigger.onkeydown = event => {
      if (['ArrowDown', 'ArrowUp'].includes(event.key)) {
        event.preventDefault();
        popup.showPopover({ source: trigger });
        current.focus();
      }
    };
    popup.onkeydown = event => {
      const active = options.indexOf(event.target);
      if (active < 0) return;
      const next = { ArrowDown: active + 1, ArrowUp: active - 1, Home: 0, End: options.length - 1 }[event.key];
      if (next == null) return;
      event.preventDefault();
      options.at(next % options.length).focus();
    };
    popup.addEventListener('focusout', event => {
      if (event.relatedTarget && event.relatedTarget !== trigger && !popup.contains(event.relatedTarget)) popup.hidePopover();
    });
    function apply(status) {
      filter = status;
      const owner = form?.elements.owner;
      ownerFilter = owner?.selectedIndex ? owner.value : null;
      tagFilter = form?.elements.tag?.value || '';
      popup.hidePopover();
      select();
    }
    for (const button of options) button.onclick = () => apply(button.dataset.filter);
    if (form) form.onsubmit = event => {
      event.preventDefault();
      apply(filter);
    };
    const clear = root.querySelector('[data-clear-filters]');
    if (clear) clear.onclick = () => {
      NBTasks.resetFilter();
      select();
    };
  }
  function periodText(task, full = false) {
    const format = value => full ? new Date(value).toLocaleDateString('ru', {
      timeZone: 'UTC', year: 'numeric', month: 'short', day: 'numeric'
    }) : date(value);
    if (task.start && task.due) return format(task.start) + ' – ' + format(task.due);
    if (task.due) return 'Срок ' + format(task.due);
    if (task.start) return 'Начало ' + format(task.start);
    return 'Без дат';
  }

  function bindPreview(root, tasks) {
    const tip = document.createElement('div');
    tip.className = 'period-preview';
    tip.id = 'period-preview';
    tip.hidden = true;
    tip.setAttribute('role', 'tooltip');
    root.append(tip);
    let active, controller;
    function hide() {
      controller?.abort();
      active?.removeAttribute('aria-describedby');
      active?.classList.remove('previewing');
      active = null;
      tip.hidden = true;
    }
    function show(row, anchor) {
      if (active === row) return;
      hide();
      const task = tasks.find(t => t.id === row.dataset.task);
      const waiting = blockers(task);
      const source = NB.state.notes.find(n => n.blocks.some(b => b.kind === 'task' && b.id === task.id));
      const { esc, icon, avatar } = NB;
      tip.innerHTML = `
        <div>${statusIcon(task.status)}${labels[task.status]}<span>${task.id}</span></div>
        <strong>${esc(task.title)}</strong>
        ${waiting.length ? `<div class="task-wait">${icon('lock',13)}Ждёт ${waiting.map(t => t.id).join(', ')}</div>` : ''}
        <div>${icon('calendar', 14)}${periodText(task, true)}</div>
        <div>${task.assignee ? avatar(task.assignee) + esc(task.assignee) : 'Исполнитель не назначен'}</div>
        ${task.description ? `<p>${esc(task.description)}</p>` : source ?
          `<div class="period-source">${icon('file', 14)}<span class="nb-clip">${esc(source.title || 'Без названия')}</span></div>` : ''}`;
      tip.hidden = false;
      const box = anchor.getBoundingClientRect();
      const { offsetWidth: width, offsetHeight: height } = tip;
      const links = [...root.querySelectorAll('.task-row[data-chain] .period')].filter(bar => bar !== anchor);
      const earlier = links.filter(bar => bar.getBoundingClientRect().top < box.top).length;
      const above = box.top > height + 18 && (box.bottom + height + 18 > innerHeight || earlier * 2 <= links.length);
      const left = (box.left + box.right - width) / 2;
      const room = root.getBoundingClientRect();
      tip.style.left = Math.max(room.left + 8, Math.min(room.right - width - 8, left)) + 'px';
      tip.style.top = Math.max(8, Math.min(innerHeight - height - 8, above ? box.top - height - 10 : box.bottom + 10)) + 'px';
      active = row;
      row.classList.add('previewing');
      row.setAttribute('aria-describedby', tip.id);
      controller = new AbortController();
      for (const type of ['scroll', 'resize', 'keydown', 'pointerdown', 'blur', 'beforetoggle', 'close']) {
        window.addEventListener(type, hide, { capture: true, signal: controller.signal });
      }
    }
    for (const row of root.querySelectorAll('.task-row')) {
      const anchor = row.querySelector('.period') || row.querySelector('.track-label');
      anchor.onpointerenter = event => {
        if (event.pointerType === 'mouse' && !event.buttons) show(row, anchor);
      };
      anchor.onpointerleave = row.onblur = () => {
        if (row === active) hide();
      };
      row.onfocus = event => {
        if (!event.relatedTarget || event.relatedTarget.closest('dialog')) return;
        requestAnimationFrame(() => {
          if (row.matches(':focus-visible') && !sheet.open) show(row, anchor);
        });
      };
    }
  }

  function bindSchedule(root, tasks, moved) {
    const timeline = root.querySelector('.timeline');
    const periods = new Map([...timeline.querySelectorAll('.period')].map(el => [el.closest('button').dataset.task, el]));
    const rows = new Map([...timeline.querySelectorAll('.task-row')].map(row => [row.dataset.task, row]));
    const edges = timeline.querySelector('.task-edges');
    const notice = timeline.querySelector('output');
    const work = new Map(tasks.map(t => [t.id, t]));
    let chain;
    function trace(id) {
      if (id === timeline.dataset.chain) return;
      if (id) timeline.dataset.chain = id;
      else delete timeline.dataset.chain;
      chain = new Set();
      // Отдельный проход в каждом направлении исключает соседние ветви общего предшественника.
      if (id) for (const previous of [true, false]) {
        const path = new Set([id]);
        for (const key of path) {
          chain.add(key);
          const links = previous ? work.get(key).depends : tasks.filter(t => t.depends.includes(key)).map(t => t.id);
          for (const link of links) if (work.has(link)) path.add(link);
        }
      }
      for (const [key,row] of rows) row.toggleAttribute('data-chain', chain.has(key));
      drawEdges();
    }
    for (const [id,row] of rows) {
      row.onpointerenter = event => { if (event.pointerType === 'mouse' && !event.buttons) trace(id); };
      row.onpointerleave = () => trace(timeline.querySelector('.task-row:focus-visible')?.dataset.task);
      row.addEventListener('focus', () => trace(id));
      row.addEventListener('blur', () => trace());
    }
    let pending;
    function clearImpact() {
      pending?.abort();
      notice.hidden = true;
      delete timeline.dataset.moving;
      for (const row of rows.values()) delete row.dataset.impact;
      drawEdges();
    }
    const plural = new Intl.PluralRules('ru');
    function impact(id, dates, days, x, y) {
      timeline.dataset.moving = id;
      rows.get(id).dataset.impact = 'source';
      const affected = NB.state.tasks.filter(t => t.depends.includes(id));
      const lines = affected.map(task => {
        const gap = dates.due && task.start ? (Date.parse(task.start) - Date.parse(dates.due)) / 86400000 : null;
        const conflict = gap !== null && gap <= 0;
        const row = rows.get(task.id);
        if (row) row.dataset.impact = conflict ? 'conflict' : 'linked';
        const timing = gap === null ? periodText(task) : gap < 0 ? `Старт за ${-gap} дн. до завершения` :
          gap === 0 ? 'Старт в день завершения' : `До старта ${gap} дн.`;
        return `<span class="${conflict ? 'conflict' : ''}">${task.id} · ${timing}</span>`;
      });
      const summary = lines.length ? `<small>Сроки зависимых задач не меняются</small>${lines.slice(0,3).join('')}` : '';
      const unit = { one: 'день', few: 'дня', many: 'дней' }[plural.select(days)];
      const delta = (days > 0 ? '+' : days < 0 ? '−' : '') + Math.abs(days) + ' ' + unit;
      const text = `<b><strong>${delta}</strong>${id} · ${periodText(dates)}</b>${summary}${lines.length > 3 ? `<span>Ещё ${lines.length - 3}</span>` : ''}`;
      if (notice.innerHTML !== text) notice.innerHTML = text;
      notice.hidden = false;
      notice.style.left = Math.max(6, Math.min(x - notice.offsetWidth / 2, innerWidth - notice.offsetWidth - 6)) + 'px';
      const above = y - notice.offsetHeight - 10;
      notice.style.top = Math.max(6, Math.min(above > 6 ? above : y + 40, innerHeight - notice.offsetHeight - 6)) + 'px';
      drawEdges();
    }
    function drawEdges() {
      const origin = timeline.getBoundingClientRect();
      const paths = [];
      for (const task of tasks) {
        if (!periods.has(task.id)) continue;
        const target = periods.get(task.id).getBoundingClientRect();
        for (const id of task.depends) {
          if (!periods.has(id)) continue;
          const src = periods.get(id).getBoundingClientRect();
          const x = src.right - origin.left, y = src.top + src.height / 2 - origin.top;
          const a = target.left - origin.left, b = target.top + target.height / 2 - origin.top;
          const turn = x + Math.min(12, Math.max(5, (a-x)/2));
          const dy = b > y ? 1 : -1;
          const path = a-x >= 18 ? `M${x} ${y} H${turn} V${b} H${a-2}` :
            `M${x} ${y} h7 v${dy*22} H${a-8} V${b} h6`;
          const effect = timeline.dataset.moving === id ? rows.get(task.id).dataset.impact :
            !timeline.dataset.moving && chain?.has(task.id) && chain.has(id) ? 'chain' : '';
          paths.push(`<path class="${effect}" d="${path} m-4 -3 l4 3 -4 3"/>`);
        }
      }
      edges.innerHTML = paths.join('');
    }
    const resize = new ResizeObserver(() => {
      if (timeline.isConnected) drawEdges();
      else resize.disconnect();
    });
    resize.observe(timeline);
    if (moved && periods.has(moved.id)) {
      requestAnimationFrame(() => {
        if (!timeline.isConnected || timeline.dataset.moving) return;
        const { id, days } = moved;
        const box = periods.get(id).getBoundingClientRect();
        impact(id, tasks.find(t => t.id === id), days, box.left + box.width / 2, box.top);
        pending = new AbortController();
        const timeout = setTimeout(clearImpact, 3000);
        pending.signal.onabort = () => clearTimeout(timeout);
        for (const type of ['keydown','pointerdown','resize','scroll','beforetoggle']) {
          window.addEventListener(type, clearImpact, {capture:true, signal:pending.signal});
        }
      });
    }
    for (const [id, period] of periods) {
      const task = work.get(id);
      const row = period.closest('button');
      row.setAttribute('aria-description', 'Сдвинуть сроки на день: Alt и стрелки вправо или влево');
      function shifted(days) {
        const shift = value => value ? new Date(Date.parse(value) + days * 86400000).toISOString().slice(0,10) : '';
        return {start: shift(task.start), due: shift(task.due)};
      }
      function commit(days) {
        const scroller = root.querySelector('.task-roadmap');
        const offset = scroller.scrollLeft;
        update(task, shifted(days), 'Дорожная карта');
        lastTask = id;
        NBStudio.notify(task, 'Сроки изменены');
        NB.save(true);
        render(root, { id, days });
        root.querySelector('.task-roadmap').scrollLeft = offset;
        root.querySelector(`[data-task="${id}"]`).focus({preventScroll:true});
      }
      row.onkeydown = e => {
        if (!e.altKey || !['ArrowLeft','ArrowRight'].includes(e.key)) return;
        e.preventDefault();
        commit(e.key === 'ArrowLeft' ? -1 : 1);
      };
      period.onpointerdown = event => {
        if (event.button !== 0 || !event.isPrimary) return;
        const track = period.parentElement.getBoundingClientRect();
        const step = track.width / Number(timeline.dataset.days);
        let days = 0, origin;
        const start = event.clientX;
        const abort = new AbortController();
        const options = {signal: abort.signal};
        period.setPointerCapture(event.pointerId);
        function move(e) {
          const distance = e.clientX - start;
          if (!origin) {
            if (Math.abs(distance) < 5) return;
            origin = period.cloneNode(false);
            origin.classList.replace('period', 'period-origin');
            origin.removeAttribute('data-sheen');
            origin.setAttribute('aria-hidden', 'true');
            period.before(origin);
            period.classList.add('rescheduling');
          }
          days = Math.round(distance / step);
          period.style.translate = days * step + 'px';
          impact(id, shifted(days), days, e.clientX, track.top);
        }
        function finish(cancel) {
          abort.abort();
          period.style.translate = '';
          period.classList.remove('rescheduling');
          if (!origin) return;
          origin.remove();
          row.addEventListener('click', e => e.stopImmediatePropagation(), {capture:true, once:true, signal:AbortSignal.timeout(250)});
          if (days && !cancel) commit(days);
          else clearImpact();
        }
        period.addEventListener('pointermove', move, options);
        period.addEventListener('pointerup', () => finish(false), options);
        period.addEventListener('lostpointercapture', () => finish(true), options);
        document.addEventListener('keydown', e => { if (e.key === 'Escape') finish(true); }, options);
      };
    }
  }

  function roadmap(tasks) {
    if (!tasks.length) return '<p>Создайте задачу, чтобы запланировать сроки.</p>';
    const day = 86400000;
    const dates = tasks.flatMap(task => [task.start, task.due]).filter(Boolean).sort();
    const today = localDay();
    const min = dates.length ? Date.parse(dates[0]) - day : today - 3 * day;
    const end = dates.length ? Date.parse(dates.at(-1)) : today;
    const scale = NB.state.scale || 'fit';
    const count = Math.ceil((end - min) / day) + 2;
    const step = scale === 'fit' ? Math.ceil(count / 8) : scale === 'day' ? 1 : 7;
    const divisions = scale === 'fit' ? 8 : Math.min(366, Math.max(4, Math.ceil(count / step)));
    const range = Math.max(count, divisions * step) * day;
    const position = day => ((Date.parse(day) - min) / range) * 100;
    const marker = (today - min + day / 2) / range * 100;
    const ticks = Array.from({ length: divisions }, (_, i) => {
      const value = min + Math.floor(i * range / day / divisions) * day;
      return `<span>${date(value)}</span>`;
    }).join('');
    const rows = [...tasks].sort((a, b) => (a.start || a.due || 'z').localeCompare(b.start || b.due || 'z'));
    const showYear = value => date(value) + ' ' + new Date(value).getUTCFullYear();
    const inRange = marker > 0 && marker < 100;
    const width = scale === 'fit' ? '100%' : 265 + divisions * (scale === 'day' ? 62 : 146) + 'px';
    return `<div class="time-scale ${scale}" style="min-width:${width};--count:${divisions}">
      <div class="dates">
        <strong>${showYear(min)} – ${showYear(min + range - day)}</strong>
        <div class="task-axis">${ticks}
          ${inRange ? `<b style="left:clamp(54px, ${marker}%, 100% - 54px)">Сегодня, ${date(today)}</b>` : ''}
        </div>
      </div>
      <div class="timeline" data-days="${range/day}">
      <svg class="task-edges" aria-hidden="true"></svg>
      <output hidden></output>
      <div class="task-grid">${inRange ? `<span class="today" style="left:${marker}%"></span>` : ''}</div>
      ${rows.map(t => {
        const interval = t.start && t.due;
        const start = position(t.start || t.due);
        const width = position(t.due) - start + 100 * day / range;
        const period = periodText(t);
        const label = NB.esc(t.title);
        return `<button class="task-row ${t.status}" data-task="${t.id}" aria-label="${t.id} · ${label} · ${labels[t.status]} · ${periodText(t, true)}">
          <span class="track-label">
            ${statusIcon(t.status)}
            <span class="nb-clip">${label}<small>${t.id} · ${period}</small></span>
          </span>
          <span class="task-track">${Number.isFinite(start) ?
            `<span class="period ${interval ? '' : 'milestone'}" data-sheen style="left:${interval ? start : start + 50 * day / range}%;width:${interval ? width : 0}%">
              ${interval ? `<span>${t.id}</span>${NB.avatar(t.assignee)}` : ''}
            </span>` : `<span data-set-dates>${NB.icon('calendar',14)}Указать даты</span>`}</span>
        </button>`;
      }).join('')}</div></div>`;
  }
})();
