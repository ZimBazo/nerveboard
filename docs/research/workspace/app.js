(() => {
  const byId = id => document.getElementById(id);
  for (const id of ['prism', 'optic']) {
    document.documentElement.style.setProperty('--' + id + '-image', `url("${byId(id).href}")`);
  }
  const content = byId('content');
  const sidebar = byId('sidebar');
  const mobile = matchMedia('(max-width: 760px)');
  const menu = byId('page-menu');
  const palette = byId('palette');
  const settings = byId('settings');
  const key = 'nervboard.workspace.lustre.v1';
  const project = 'Запуск каталога';
  const paths = {
    home: 'M2 7l8-4.5L18 7l-8 4.5ZM2 10.5l8 4.5 8-4.5M2 14l8 4.5 8-4.5',
    northeast: 'M4 16 16 4M5 4h11v11',
    recent: 'M2 4v5h5M2.4 8.6A7.7 7.7 0 1 1 4 15M10 6v4l3 2',
    plus: 'M10 3v14M3 10h14',
    minus: 'M3 10h14',
    check: 'M3 10l4.5 4.5L17 5',
    close: 'M4 4l12 12M16 4L4 16',
    'chevron-down': 'M5 8l5 5 5-5',
    back: 'M12 4l-6 6 6 6',
    forward: 'M8 4l6 6-6 6',
    'arrow-up': 'M10 17V3M4 9l6-6 6 6',
    'arrow-down': 'M10 3v14M4 11l6 6 6-6',
    grip: 'M7 4h.5M7 10h.5M7 16h.5M12.5 4h.5M12.5 10h.5M12.5 16h.5',
    more: 'M3 10h.5M9.75 10h.5M16.5 10h.5',
    file: 'M4 3q0-1 1-1h6l5 5v10q0 1-1 1H5q-1 0-1-1zM11 2v5h5M7 11h6M7 14h4',
    calendar: 'M3 4h14a1 1 0 0 1 1 1v12H2V5a1 1 0 0 1 1-1M2 8h16M6 2v4M14 2v4',
    trash: 'M2 5h16M7 5V2h6v3M4 5l1 13h10l1-13M8 8v7M12 8v7',
    link: 'M9 6l3-3a3.55 3.55 0 0 1 5 5l-3 3M11 14l-3 3a3.55 3.55 0 0 1-5-5l3-3M7 13l6-6',
    expand: 'M3 8V3h5M12 3h5v5M17 12v5h-5M8 17H3v-5',
    search: 'M14.5 8.5a6 6 0 1 0-12 0 6 6 0 1 0 12 0M13 13l5 5',
    task: 'M17.5 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0M6.5 10l2.3 2.3L14 7.5',
    pen: 'M3 17l1-4L14 3q1-1 2 0l1 1q1 1 0 2L7 16zM12 5l3 3',
    board: 'M3 2.5h14a1 1 0 0 1 1 1V14H2V3.5a1 1 0 0 1 1-1M2 14h16M7 14l-2 4M13 14l2 4M6 7h4m-4 3h7',
    star: 'M10 1.5l2.6 5.3 5.9.9-4.2 4.1.9 5.9-5.2-2.8-5.2 2.8.9-5.9-4.2-4.1 5.9-.9z',
    settings: 'M8 2h4l.5 2 2 .9 2-.5 2 3.3-1.6 1.5v1.9l1.6 1.4-2 3.3-2-.6-2 .9L12 18H8l-.5-1.9-2-.9-2 .6-2-3.3 1.6-1.4V9.2L1.5 7.7l2-3.3 2 .5 2-.9zM13 10a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
    panel: 'M3 3h14q1 0 1 1v12q0 1-1 1H3q-1 0-1-1V4q0-1 1-1zM7.5 3v14',
    folder: 'M2 8V5q0-2 2-2h4l2.5 2.5H16q2 0 2 2V15q0 2-2 2H4q-2 0-2-2zM2 8.5h16M5 12h3',
    mine: 'M8 9a3.2 3.2 0 1 1 0-6.4A3.2 3.2 0 1 1 8 9M2 17c0-6 6-6 8-5M12 14l2 2 4-5',
    moon: 'M17 12a7.4 7.4 0 1 1-9-9 7.4 7.4 0 0 0 9 9z',
    sun: 'M14 10a4 4 0 1 1-8 0 4 4 0 1 1 8 0M10 1v2M10 17v2M1 10h2M17 10h2M4 4l1.3 1.3M14.7 14.7L16 16M4 16l1.3-1.3M14.7 5.3L16 4',
    copy: 'M6 6h11v12H6zM3 14H2V2h11v1',
    kanban: 'M3 3h3v14H3zM9 3h3v9H9zM15 3h3v6h-3z',
    list: 'M2 5h1M6 5h12M2 10h1M6 10h12M2 15h1M6 15h12',
    roadmap: 'M2 4h8v2H2zM6 9h9v2H6zM12 14h6v2h-6z',
    filter: 'M2 5h16M5 10h10M8 15h4'
  };
  function icon(name, size = 16) {
    const width = ['more', 'grip'].includes(name) ? 2.6 : 1.55;
    return `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 20 20"
      fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"
      stroke-width="${width}"><path d="${paths[name]}"/></svg>`;
  }
  function esc(text) {
    return String(text ?? '').replaceAll('&', '&amp;').replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;').replaceAll('"', '&quot;').replaceAll("'", '&#39;');
  }
  function plainText(markup) {
    const template = document.createElement('template');
    template.innerHTML = markup;
    return template.content.textContent;
  }
  function action(name, label, attr, size = 16, style = '') {
    return `<button class="nb-icon ${style}" aria-label="${esc(label)}" title="${esc(label)}" ${attr}>${icon(name, size)}</button>`;
  }
  function avatar(name) {
    if (!name) return '';
    const initials = name.split(' ').map(part => part[0]).join('');
    return `<span class="nb-avatar ${name === state.people[0] ? 'me' : ''}" title="${esc(name)}"
      aria-label="${esc(name)}">${esc(initials)}</span>`;
  }

  const people = ['Алина Орлова', 'Борис Соколов', 'Вера Лебедева'];
  function load() {
    try {
      const data = JSON.parse(localStorage.getItem(key));
      if (data) return data;
    } catch {
      byId('storage-warning').hidden = false;
    }
    return {
      notes: NBNotes(), tasks: NBTasks.seed(people), people, noteId: 'plan', view: 'home', recent: [],
      favorites: [], folded: [], theme: 'dark', mode: 'kanban', mine: false, collapsed: false
    };
  }
  const state = load();
  const saved = byId('saved');
  let hideSaved, clearSaved;
  function dismissSaved() {
    saved.classList.remove('visible');
    clearSaved = setTimeout(() => saved.replaceChildren(), 280);
  }
  function save(announce = false) {
    try {
      localStorage.setItem(key, JSON.stringify(state));
      byId('storage-warning').hidden = true;
    } catch {
      clearTimeout(hideSaved);
      clearTimeout(clearSaved);
      saved.classList.remove('visible');
      saved.replaceChildren();
      byId('storage-warning').hidden = false;
      return;
    }
    if (!announce) return;
    clearTimeout(clearSaved);
    if (!saved.classList.contains('visible')) {
      saved.innerHTML = `${icon('check', 14)}<span>Сохранено локально</span>`;
      saved.classList.add('visible');
    }
    clearTimeout(hideSaved);
    hideSaved = setTimeout(dismissSaved, 1750);
  }

  const findNote = id => state.notes.find(page => page.id === id);
  const titleOf = id => findNote(id)?.title?.trim() || 'Без названия';
  const here = () => ({ view: state.view, noteId: state.noteId, mine: state.mine });
  const history = [here()];
  let cursor = 0;
  let mobileOpen = false;
  function rememberPage(id) {
    state.recent = [id, ...state.recent.filter(item => item !== id)].slice(0, 3);
  }
  function go(view, id, created = false) {
    const mine = view === 'tasks' && id === 'mine';
    if (view === 'tasks' && (state.view !== view || state.mine !== mine)) NBTasks.resetFilter();
    state.mine = mine;
    state.view = view;
    if (view === 'note') {
      state.noteId = id;
      rememberPage(id);
      for (let note = findNote(id); note?.parent; note = findNote(note.parent)) {
        state.folded = state.folded.filter(item => item !== note.parent);
      }
    }
    const last = history[cursor];
    if (last.view !== view || last.noteId !== state.noteId || last.mine !== state.mine) {
      history.splice(++cursor, Infinity, here());
    }
    mobileOpen = false;
    save(created);
    render();
    content.scrollTop = 0;
    content.focus({ preventScroll: true });
  }
  function newPage(parent = null, source = null) {
    const page = {
      id: crypto.randomUUID(), title: source ? titleOf(source.id) + ' (копия)' : '',
      date: new Date().toLocaleDateString('sv-SE'),
      blocks: source ? structuredClone(source.blocks) : [], cover: source?.cover, parent
    };
    state.notes.push(page);
    go('note', page.id, true);
    if (!source) content.querySelector('h1[contenteditable]')?.focus();
  }
  function updateTitle(id, title) {
    findNote(id).title = title;
    document.querySelectorAll('[data-title]').forEach(node => {
      if (node.dataset.title !== id) return;
      node.textContent = titleOf(id);
      node.title = titleOf(id);
    });
    if (state.noteId === id) document.title = titleOf(id) + ' · Nervboard';
    save(true);
  }

  function destination(name, text, attr, extra = '') {
    return `<button class="nb-destination" ${attr}>${icon(name, 18)}<span class="nb-clip">${text}</span>${extra}</button>`;
  }
  function row(name, text, attr, active) {
    return `<div class="nb-nav-row ${active ? 'active' : ''}">
      ${destination(name, text, attr + (active ? ' aria-current="page"' : ''))}</div>`;
  }
  function titleLabel(id) {
    return `<span class="nb-clip" data-title="${id}" title="${esc(titleOf(id))}">${esc(titleOf(id))}</span>`;
  }
  function entry(note, depth, favorite = false) {
    const { id } = note;
    const children = state.notes.filter(item => item.parent === id);
    const active = state.view === 'note' && id === state.noteId;
    const open = !state.folded.includes(id);
    const branch = children.length && !favorite ? action('chevron-down',
      (open ? 'Свернуть' : 'Развернуть') + ' подстраницы', `data-fold="${id}" aria-expanded="${open}"`, 14, 'branch') : '';
    return `<div class="nb-nav-row ${active ? 'active' : ''}" style="--indent:${Math.min(5, depth) * 15}px">
      ${branch}
      <button class="nb-destination" data-page="${id}" ${active ? 'aria-current="page"' : ''}>
        ${icon('file', 17)}${titleLabel(id)}
      </button>
      ${favorite ? '' : action('plus', 'Добавить вложенную страницу', `data-child="${id}"`, 14, 'add-child')}
    </div>` + (favorite || !open ? '' : children.map(child => entry(child, depth + 1)).join(''));
  }
  function tree() {
    const mine = state.view === 'tasks' && state.mine;
    const favorites = state.favorites.map(id => entry(findNote(id), 0, true)).join('');
    const projectOpen = !state.folded.includes('project');
    byId('tree').innerHTML = `
      ${destination('search', 'Поиск', 'data-action="search"', '<kbd>⌘ K</kbd>')}
      ${destination('plus', 'Новая задача', 'data-action="create" data-sheen', '<kbd>⌘ ↵</kbd>')}
      ${row('home', 'Студия', 'data-action="home"', state.view === 'home')}
      ${row('mine', 'Мои задачи', 'data-action="mine"', mine)}
      ${favorites ? '<div class="nb-group">Избранное</div>' + favorites : ''}
      <div class="nb-group">Проекты</div>
      <div class="nb-nav-row folder">
        ${destination('folder', project, `data-fold="project" aria-expanded="${projectOpen}"`, icon('chevron-down', 14))}
      </div>
      ${projectOpen ? `<div class="nb-children">
        ${row('task', 'Задачи', 'data-action="tasks"', state.view === 'tasks' && !mine)}
        ${row('board', 'Доска', 'data-action="board"', state.view === 'board')}
      </div>` : ''}
      <div class="nb-group">Страницы${action('plus', 'Новая страница', 'data-action="page"')}</div>
      ${state.notes.filter(n => !n.parent).map(n => entry(n, 0)).join('')}`;
  }
  function account() {
    const dark = state.theme === 'dark';
    byId('account').innerHTML = `
      ${destination('settings', 'Настройки', 'data-action="settings"')}
      <div>${avatar(people[0])}<span>${people[0]}</span><small>Демо</small>
      ${action(dark ? 'sun' : 'moon', dark ? 'Светлая тема' : 'Тёмная тема', 'data-action="theme"', 17)}</div>`;
  }
  function toolbar() {
    const { view, noteId, mine } = state;
    const name = view === 'home' ? 'Студия' : view === 'note' ? titleOf(noteId) : view === 'board' ? 'Доска' : mine ? 'Мои задачи' : 'Задачи';
    const favorite = state.favorites.includes(noteId);
    document.title = name + ' · Nervboard';
    byId('topbar').innerHTML = `
      ${mobile.matches || state.collapsed ? action('panel', 'Открыть меню', 'data-action="toggle" aria-expanded="false" aria-controls="sidebar"') : ''}
      <div class="nb-history">
        ${action('back', 'Назад', 'data-action="back"' + (!cursor ? ' disabled' : ''), 14)}
        ${action('forward', 'Вперёд', 'data-action="forward"' + (cursor === history.length - 1 ? ' disabled' : ''), 14)}
      </div>
      <div class="nb-path">
        ${view === 'home' ? icon('folder') + project : `
          <span class="nb-project nb-clip">${project}</span><i>${icon('forward', 12)}</i>
          ${icon(view === 'note' ? 'file' : view === 'board' ? 'board' : mine ? 'mine' : 'task', 16)}
          ${view === 'note' ? titleLabel(noteId) : name}`}
      </div>
      ${view === 'note' ? `
        ${action('star', favorite ? 'Убрать из избранного' : 'Добавить в избранное', `data-action="star" aria-pressed="${favorite}"`, 17)}
        ${action('more', 'Меню страницы', 'popovertarget="page-menu"', 18)}` : ''}`;
    menu.innerHTML = `
      <button data-action="child">${icon('plus')}Добавить вложенную страницу</button>
      <button data-action="duplicate">${icon('copy')}Дублировать страницу</button>
      <button data-action="board">${icon('board')}Открыть доску</button>`;
  }

  function layout() {
    sidebar.hidden = mobile.matches ? !mobileOpen : state.collapsed;
    byId('workspace').inert = mobile.matches && mobileOpen;
    byId('veil').hidden = !byId('workspace').inert;
    toolbar();
  }
  function toggleSidebar() {
    if (mobile.matches) mobileOpen = !mobileOpen;
    else state.collapsed = !state.collapsed;
    layout();
    save();
    const target = sidebar.hidden ? byId('topbar') : sidebar;
    target.querySelector('[data-action="toggle"]').focus();
  }
  function render() {
    document.documentElement.dataset.theme = state.theme;
    tree();
    account();
    layout();
    content.replaceChildren();
    content.dataset.view = state.view;
    if (state.view === 'home') renderHome(content);
    if (state.view === 'note') renderEditor(content, findNote(state.noteId));
    if (state.view === 'tasks') NBTasks.render(content);
    if (state.view === 'board') renderBoard(content);
  }

  function theme(value) {
    state.theme = value;
    document.documentElement.dataset.theme = value;
    account();
    save();
  }
  function preferences() {
    settings.innerHTML = `
      <header><h2>Настройки</h2>${action('close', 'Закрыть настройки', 'data-dismiss')}</header>
      <section>
        <label>Тема<select id="theme"><option value="dark">Тёмная</option><option value="light">Светлая</option></select></label>
        <label>Задачи при открытии<select id="default-mode">
          ${Object.entries(NBTasks.modes).map(([value, text]) => `<option value="${value}">${text}</option>`).join('')}
        </select></label>
        <h3>Студия · участники демо</h3>
        ${people.map((name, i) => `<div class="person">${avatar(name)}${esc(name)}${i ? '' : '<small>Вы</small>'}</div>`).join('')}
        <p>Демоданные хранятся в этом браузере. Участники не видят ваши изменения.</p>
      </section>`;
    byId('theme').value = state.theme;
    byId('theme').onchange = event => theme(event.target.value);
    byId('default-mode').value = state.mode;
    byId('default-mode').onchange = event => {
      state.mode = event.target.value;
      if (state.view === 'tasks') render();
      save();
    };
    settings.showModal();
  }

  function search() {
    palette.innerHTML = `
      <div class="nb-query">${icon('search', 20)}
        <input type="search" aria-label="Поиск" placeholder="Поиск и команды">
        <button class="nb-icon" aria-label="Закрыть поиск" title="Закрыть поиск" data-dismiss><kbd>Esc</kbd></button>
      </div>
      <div id="results"></div>
      <footer><kbd>↑ ↓</kbd>Выбрать <kbd>↵</kbd>Открыть</footer>`;
    const input = palette.querySelector('input');
    const results = byId('results');
    const choices = [
      ...state.notes.map(n => ({
        name: titleOf(n.id), mark: icon('file'), type: 'Страница',
        extra: plainText(n.blocks.map(b => b.text).join(' ')), run: () => go('note', n.id)
      })),
      ...state.tasks.map(t => ({
        name: t.title, mark: NB.statusIcon(t.status), type: t.id, extra: t.description, run: () => NB.openTask(t.id)
      })),
      ...[
        ['Студия', 'home', () => go('home')],
        ['Новая страница', 'plus', () => newPage()],
        ['Новая задача', 'plus', () => NB.newTask()],
        ['Мои задачи', 'mine', () => go('tasks', 'mine')],
        ['Задачи', 'task', () => go('tasks')],
        ['Доска', 'board', () => go('board')],
        ['Настройки', 'settings', preferences],
        ['Сменить тему', 'sun', () => theme(state.theme === 'dark' ? 'light' : 'dark')]
      ].map(([name, mark, run]) => ({ name, mark: icon(mark), type: 'Команда', run }))
    ];
    let position = 0;
    function select(index) {
      const rows = results.querySelectorAll('button');
      if (!rows.length) return;
      rows[position]?.classList.remove('current');
      position = (index + rows.length) % rows.length;
      rows[position].classList.add('current');
      rows[position].scrollIntoView({ block: 'nearest' });
    }
    function filter() {
      const word = input.value.toLowerCase().trim();
      const hits = choices.filter(c => [c.name, c.type, c.extra].join(' ').toLowerCase().includes(word));
      results.innerHTML = hits.map((c, i) => `
        <button data-index="${i}">${c.mark}<span class="nb-clip">${esc(c.name)}</span><small>${c.type}</small></button>`
      ).join('') || '<p>Совпадений нет. Попробуйте другое название или номер задачи.</p>';
      results.onclick = event => {
        const row = event.target.closest('button');
        if (!row) return;
        palette.close();
        hits[row.dataset.index].run();
      };
      select(0);
    }
    input.oninput = filter;
    input.onkeydown = event => {
      if (event.key === 'Enter') results.querySelector('.current')?.click();
      if (event.key === 'Escape') {
        event.preventDefault();
        palette.close();
      }
      if (['ArrowUp', 'ArrowDown'].includes(event.key)) {
        event.preventDefault();
        select(position + (event.key === 'ArrowDown' ? 1 : -1));
      }
    };
    palette.showModal();
    input.focus();
    filter();
  }

  function toggle(list, id) {
    const index = list.indexOf(id);
    if (index === -1) list.push(id);
    else list.splice(index, 1);
    save();
  }
  function move(delta) {
    cursor += delta;
    Object.assign(state, history[cursor]);
    if (state.view === 'tasks') NBTasks.resetFilter();
    if (state.view === 'note') rememberPage(state.noteId);
    save();
    render();
    content.scrollTop = 0;
  }
  const commands = {
    home: () => go('home'),
    back: () => move(-1),
    forward: () => move(1),
    tasks: () => go('tasks'),
    mine: () => go('tasks', 'mine'),
    board: () => go('board'),
    settings: preferences,
    create: () => NB.newTask(),
    search,
    toggle: toggleSidebar,
    page: () => newPage(),
    child: () => newPage(state.noteId),
    duplicate: () => {
      const note = findNote(state.noteId);
      newPage(note.parent, note);
    },
    star: () => {
      toggle(state.favorites, state.noteId);
      tree();
      toolbar();
      document.querySelector('[data-action=star]').focus();
    },
    theme: () => {
      theme(state.theme === 'dark' ? 'light' : 'dark');
      byId('account').querySelector('[data-action=theme]').focus();
    }
  };
  byId('brand').insertAdjacentHTML('beforeend',
    action('panel', 'Свернуть меню', 'data-action="toggle" aria-expanded="true" aria-controls="sidebar"', 18));
  const favicon = document.createElement('link');
  favicon.rel = 'icon';
  favicon.href = 'data:image/svg+xml,' + encodeURIComponent(byId('mark').outerHTML);
  document.head.append(favicon);
  function onClick(event) {
    const button = event.target.closest('button');
    if (!button) return;
    if (menu.contains(button)) menu.hidePopover();
    const { action, page, child, fold } = button.dataset;
    if (page) go('note', page);
    if (child) newPage(child);
    if (fold) {
      toggle(state.folded, fold);
      tree();
      sidebar.querySelector(`[data-fold="${fold}"]`).focus();
    }
    if (action) commands[action]();
  }
  [sidebar, byId('topbar'), menu].forEach(node => node.addEventListener('click', onClick));
  byId('veil').onclick = toggleSidebar;
  mobile.onchange = () => { mobileOpen = false; layout(); };
  const sheen = matchMedia('(hover: hover) and (pointer: fine) and (prefers-reduced-motion: no-preference)');
  let frame, pointer;
  function trackLight(event) {
    const target = event.target.closest('[data-sheen]');
    if (!target || event.pointerType === 'touch') return;
    pointer = { target, x: event.clientX, y: event.clientY };
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = null;
      const { target, x, y } = pointer;
      pointer = null;
      if (!target.isConnected || !target.matches(':hover')) return;
      const bounds = target.getBoundingClientRect();
      target.style.setProperty('--light-x', (x - bounds.left) / bounds.width * 100 + '%');
      target.style.setProperty('--light-y', (y - bounds.top) / bounds.height * 100 + '%');
    });
  }
  function updateTracking() {
    if (sheen.matches) document.addEventListener('pointermove', trackLight, { passive: true });
    else {
      document.removeEventListener('pointermove', trackLight);
      cancelAnimationFrame(frame);
      frame = pointer = null;
    }
  }
  sheen.onchange = updateTracking;
  updateTracking();
  document.addEventListener('keydown', event => {
    if (event.defaultPrevented || document.querySelector('dialog[open]')) return;
    if ((event.ctrlKey || event.metaKey) && event.code === 'KeyK') {
      event.preventDefault();
      search();
    }
    if ((event.ctrlKey || event.metaKey) && event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      commands.create();
    }
    if (mobileOpen && event.key === 'Escape') toggleSidebar();
  });
  document.querySelectorAll('dialog').forEach(dialog => {
    dialog.addEventListener('click', event => {
      if (event.target.closest('[data-dismiss]')) dialog.close();
      if (event.target !== dialog) return;
      const rect = dialog.getBoundingClientRect();
      if (event.clientX < rect.left || event.clientX > rect.right ||
          event.clientY < rect.top || event.clientY > rect.bottom) dialog.close();
    });
  });

  window.NB = {
    state, save, render, esc, plainText, icon, avatar, go, updateTitle, action,
    statusIcon: NBTasks.statusIcon, openTask: NBTasks.open, newTask: NBTasks.create
  };
  render();
})();
