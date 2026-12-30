(() => {
  const byId = id => document.getElementById(id);
  for (const id of ['prism', 'optic']) {
    document.documentElement.style.setProperty('--' + id + '-image', `url("${byId(id).href}")`);
  }
  const content = byId('content');
  const sidebar = byId('sidebar');
  const agentEntry = document.querySelector('.agent-entry');
  const mobile = matchMedia('(max-width: 760px)');
  const menu = byId('page-menu');
  const palette = byId('palette');
  const baseKey = 'nervboard.workspace.studio4.v1';
  let key = baseKey;
  let stored;
  const sections = {
    home: 'Студия', inbox: 'Входящие', mine: 'Мои задачи', project: 'Обзор проекта',
    tasks: 'Задачи', board: 'Доска', archive: 'Архив', trash: 'Корзина'
  };
  const paths = {
    inbox: 'M2 10l3-7h10l3 7v6a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1zM2 10h5q0 4 3 4t3-4h5',
    archive: 'M2 3h16v4H2zM4 7v10h12V7M8 10h4',
    profile: 'M13.5 6a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0M3 17q1-5 7-5t7 5',
    lock: 'M5 8V6a5 5 0 0 1 10 0v2M3 8h14v10H3zM10 12v2',
    palette: 'M10 2a8 8 0 1 0 0 16c3 0-3-6 3-6h2c5 0 3-10-5-10M6 8h.6M10 5.8h.6M14 8h.6M5.5 12h.6',
    keys: 'M2 4h16v12H2zM5 8h.2M8 8h.2M11 8h.2M14 8h.2M7 12h6',
    bell: 'M3 14l2-3V8a5 5 0 1 1 10 0v3l2 3zM8 17q2 2 4 0',
    bot: 'M10 2v3M3 5h14v12H3zM7 10v2M13 10v2M1 9v4M19 9v4',
    mods: 'M3 3h5v2a2 2 0 0 0 4 0V3h5v5a2 2 0 1 1 0 4v5H3v-5a2 2 0 1 0 0-4z',
    data: 'M3 5a7 3 0 1 1 14 0a7 3 0 1 1-14 0v10a7 3 0 0 0 14 0V5M3 10a7 3 0 0 0 14 0',
    team: 'M11 7a3 3 0 1 1-6 0 3 3 0 1 1 6 0M2 17q0-5 6-5t6 5M14 4q4 3 0 6M15 12q3 1 3 5',
    login: 'M9 3h8v14H9M2 10h10M8 6l4 4-4 4',
    chart: 'M3 17V9M10 17V3M17 17v-5',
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
    const initials = name.trim().split(/\s+/).slice(0, 2).map(part => part[0]).join('');
    return `<span class="nb-avatar ${name === state.people[0] ? 'me' : ''}" title="${esc(name)}"
      aria-label="${esc(name)}">${esc(initials)}</span>`;
  }

  function fresh(name = 'Студия', project = 'Запуск каталога', user = 'Алина Орлова', demo = true) {
    const people = demo ? [user, 'Борис Соколов', 'Вера Лебедева'] : [user];
    return {
      name, project, people, demo, notes: demo ? NBNotes() : [], tasks: demo ? NBTasks.seed(people) : [],
      noteId: demo ? 'plan' : null, view: 'home', recent: [], favorites: [], folded: [],
      archivedNotes: [], archivedTasks: [], trashedNotes: [], trashedTasks: [],
      nextTask: demo ? 9 : 1, prefs: NBSettings.defaults(demo), mode: 'kanban', mine: false, collapsed: false,
      inbox: demo ? [
        {id:'ЗАП-5', action:'Назначено вам', read:false},
        {id:'ЗАП-3', action:'Борис обновил сроки', read:false},
        {id:'ЗАП-8', action:'Задача завершена', read:true}
      ] : [], widgets: {}
    };
  }
  function load() {
    try {
      const active = localStorage.getItem(baseKey + '.active');
      if (active && active.startsWith(baseKey + '.space.')) key = active;
      stored = localStorage.getItem(key);
      const data = JSON.parse(stored);
      if (data) return data;
    } catch {
      byId('storage-warning').hidden = false;
    }
    return fresh();
  }
  const state = load();
  state.prefs.botPosition ??= 'sidebar';
  const saved = byId('saved');
  let hideSaved, clearSaved;
  function dismissSaved() {
    saved.classList.remove('visible');
    clearSaved = setTimeout(() => saved.replaceChildren(), 280);
  }
  function save(announce = false) {
    const failure = persist(state);
    if (failure) {
      clearTimeout(hideSaved);
      clearTimeout(clearSaved);
      saved.classList.remove('visible');
      saved.replaceChildren();
      byId('storage-warning').textContent = failure + ' Скопируйте несохранённый текст перед уходом.';
      byId('storage-warning').hidden = false;
      return false;
    }
    if (!announce) return true;
    clearTimeout(clearSaved);
    if (!saved.classList.contains('visible')) {
      saved.innerHTML = `${icon('check', 14)}<span>Сохранено локально</span>`;
      saved.classList.add('visible');
    }
    clearTimeout(hideSaved);
    hideSaved = setTimeout(dismissSaved, 1750);
    return true;
  }

  // Навигация тоже сохраняет пространство и не должна затирать правки другой вкладки.
  function persist(data) {
    try {
      if (localStorage.getItem(key) !== stored) return 'Пространство изменилось в другой вкладке. Перезагрузите страницу и повторите поручение.';
      const next = JSON.stringify(data);
      localStorage.setItem(key, next);
      stored = next;
      byId('storage-warning').hidden = true;
      return '';
    } catch {
      return 'Браузер не сохранил изменения. Проверьте доступ и свободное место, затем повторите.';
    }
  }

  function saveProposal(changes) {
    const failure = persist({ ...state, ...changes });
    if (!failure) Object.assign(state, changes);
    return failure;
  }

  const findNote = id => state.notes.find(page => page.id === id);
  const itemTitle = item => item?.title?.trim() || 'Без названия';
  const titleOf = id => itemTitle(findNote(id));
  function storedLink(type, match) {
    const archived = state['archived' + type].find(match);
    const item = archived || state['trashed' + type].find(match);
    if (!item) return;
    return {
      type, id:item.id, title:itemTitle(item),
      view:archived ? 'archive' : 'trash', status:archived ? 'В архиве' : 'В корзине'
    };
  }
  function pageLink(id) {
    const active = findNote(id);
    if (active) return {view:'note', title:itemTitle(active)};
    return storedLink('Notes', note => note.id === id);
  }
  const here = () => ({ view: state.view, noteId: state.noteId, mine: state.mine });
  const history = [here()];
  let cursor = 0;
  let mobileOpen = false;
  function rememberView() {
    const entry = history[cursor];
    if (entry.view !== content.dataset.view) return;
    entry.scrollTop = content.scrollTop;
    if (entry.view === 'tasks') entry.tasks = NBTasks.captureView(content);
    if (entry.view === 'board') {
      const items = content.querySelectorAll('.canvas .board-item.selected');
      entry.boardItem = items.length === 1 ? items[0].dataset.id : undefined;
    }
  }
  function rememberPage(id) {
    state.recent = [id, ...state.recent.filter(item => item !== id)].slice(0, 3);
    let note = findNote(id);
    while (note?.parent) {
      note = findNote(note.parent);
      if (note) state.folded = state.folded.filter(item => item !== note.id);
    }
  }
  function openStoredTask(source) {
    const row = storedLink('Tasks', task => task.id === source.id);
    if (!row) return false;
    if (source.agent) NBAgent.close();
    go(row.view, row);
    // В одной заметке, ленте или сводке несколько ссылок могут вести к одной задаче.
    history[cursor].taskSource = source;
    return true;
  }
  function openBoardPreview() {
    transitionBoard(() => {
      go('board');
      history[cursor].fromPreview = true;
    });
  }
  function transitionBoard(navigate) {
    const html = document.documentElement;
    if (!document.startViewTransition || html.dataset.motion === 'off') return navigate();
    if (html.classList.contains('opening-board')) return;
    html.classList.add('opening-board');
    const source = history[cursor];
    const transition = document.startViewTransition(() => {
      if (history[cursor] === source) navigate();
    });
    transition.finished.finally(() => html.classList.remove('opening-board'));
  }
  function go(view, id, created = false) {
    rememberView();
    let row;
    if (view === 'note') {
      const page = pageLink(id);
      view = page?.view || 'archive';
      if (page?.status) row = page;
    } else if (view === 'archive' || view === 'trash') row = id;
    const mine = view === 'tasks' && id === 'mine';
    if (view === 'tasks' && (state.view !== view || state.mine !== mine || id?.status)) NBTasks.resetFilter(id?.status);
    state.mine = mine;
    state.view = view;
    if (view === 'note') {
      state.noteId = id;
      rememberPage(id);
    }
    const last = history[cursor];
    if (row || last.view !== view || last.noteId !== state.noteId || last.mine !== state.mine) {
      history.splice(++cursor, Infinity, here());
    }
    if (row) history[cursor].libraryItem = {type:row.type, id:row.id};
    mobileOpen = false;
    save(created);
    render();
    content.scrollTop = 0;
    const target = row && NBStudio.restoreButton(row);
    (target || content).focus({ preventScroll: true });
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
    const name = titleOf(id);
    document.querySelectorAll('[data-title]').forEach(node => {
      if (node.dataset.title !== id) return;
      node.title = name;
      node.innerHTML = clippedTitle(name);
    });
    if (state.noteId === id) document.title = name + ' · Nervboard';
    save(true);
  }

  function destination(name, text, attr, extra = '') {
    return `<button class="nb-destination" ${attr}>${icon(name, 18)}<span class="nb-clip">${text}</span>${extra}</button>`;
  }
  function row(name, text, attr, active, extra = '') {
    return `<div class="nb-nav-row ${active ? 'active' : ''}">
      ${destination(name, text, attr + (active ? ' aria-current="page"' : ''), extra)}</div>`;
  }
  function clippedTitle(name) {
    // В серии однотипных названий номер должен оставаться видимым после многоточия.
    const number = name.match(/\s+(?:№\s*)?\d{1,6}$/);
    if (!number) return esc(name);
    return `<span class="nb-numbered"><span class="nb-clip">${esc(name.slice(0, number.index))}</span><span>${esc(number[0])}</span></span>`;
  }
  function titleLabel(id) {
    const name = titleOf(id);
    return `<span class="nb-clip" data-title="${id}" title="${esc(name)}">${clippedTitle(name)}</span>`;
  }
  function entry(note, depth, favorite = false) {
    const { id } = note;
    const children = favorite ? [] : state.notes.filter(item => item.parent === id);
    const active = state.view === 'note' && id === state.noteId;
    const open = !state.folded.includes(id);
    const description = `aria-describedby="tree-page-${id}"`;
    const branch = children.length ? action('chevron-down', (open ? 'Свернуть' : 'Развернуть') + ' подстраницы',
      `data-fold="${id}" aria-expanded="${open}" ${description}`, 14, 'branch') : '';
    return `<div class="nb-nav-row ${active ? 'active' : ''}" style="--indent:${Math.min(5, depth) * 15}px">
      ${branch}
      <button class="nb-destination" data-page="${id}" ${favorite ? '' : `id="tree-page-${id}"`} ${active ? 'aria-current="page"' : ''}>
        ${icon('file', 17)}${titleLabel(id)}
      </button>
      ${favorite ? '' : action('plus', 'Добавить вложенную страницу', `data-child="${id}" ${description}`, 14, 'add-child')}
    </div>` + (open ? children.map(child => entry(child, depth + 1)).join('') : '');
  }
  function tree() {
    const mine = state.view === 'tasks' && state.mine;
    // Восстановленная отдельно ветка видна наверху до возвращения родителя.
    const activePages = new Set(state.notes.map(note => note.id));
    const favorites = state.favorites.map(findNote).filter(Boolean);
    const favoritesOpen = !state.folded.includes('favorites');
    const unread = state.prefs.badges ? NBStudio.unread() : 0;
    const projectOpen = !state.folded.includes('project');
    byId('tree-search').innerHTML = destination('search', 'Поиск', 'data-action="search"',
      state.prefs.shortcuts ? '<kbd>⌘ K</kbd>' : '');
    byId('tree-list').innerHTML = `
      ${destination('plus', 'Новая задача', 'data-action="create"', state.prefs.shortcuts ? '<kbd>⌘ ↵</kbd>' : '')}
      ${row('home', 'Студия', 'data-action="home"', state.view === 'home')}
      ${row('inbox', 'Входящие', 'data-action="inbox"', state.view === 'inbox', unread ? '<small>' + unread + '</small>' : '')}
      ${row('mine', 'Мои задачи', 'data-action="mine"', mine)}
      ${favorites.length ? `<button class="nb-group nb-favorites" data-fold="favorites" aria-expanded="${favoritesOpen}">
        Избранное<span>${favorites.length}</span>${icon('chevron-down', 14)}
      </button>` : ''}
      ${favoritesOpen ? favorites.map(note => entry(note, 0, true)).join('') : ''}
      <div class="nb-group">Проекты</div>
      <div class="nb-nav-row folder ${state.view === 'project' ? 'active' : ''}">
        ${destination('folder', esc(state.project), 'data-action="project" title="Обзор проекта"' + (state.view === 'project' ? ' aria-current="page"' : ''))}
        ${action('chevron-down', projectOpen ? 'Свернуть проект' : 'Развернуть проект',
          `data-fold="project" aria-expanded="${projectOpen}"`, 14)}
      </div>
      ${projectOpen ? `<div class="nb-children">
        ${row('task', 'Задачи', 'data-action="tasks"', state.view === 'tasks' && !mine)}
        ${row('board', 'Доска', 'data-action="board"', state.view === 'board')}
      </div>` : ''}
      <div class="nb-group">Страницы${action('plus', 'Новая страница', 'data-action="page"')}</div>
      ${state.notes.filter(n => !activePages.has(n.parent)).map(n => entry(n, 0)).join('')}
      <div class="nb-library">
        ${row('archive', 'Архив', 'data-action="archive"', state.view === 'archive')}
        ${row('trash', 'Корзина', 'data-action="trash"', state.view === 'trash')}
      </div>`;
    if (state.prefs.botPosition === 'floating') {
      saved.after(agentEntry);
      agentEntry.onclick = commands.agent;
    } else {
      byId('tree-list').querySelector('[data-action=create]').after(agentEntry);
      agentEntry.onclick = null;
    }
    NBAgent.badge();
  }
  function account() {
    const dark = document.documentElement.dataset.theme === 'dark';
    byId('account').innerHTML = `
      <div><button data-action="profile" title="${esc(state.people[0])}">${avatar(state.people[0])}<span class="nb-clip">${esc(state.people[0].split(' ')[0])}</span><small>${state.demo ? 'Демо' : 'Локально'}</small></button>
      ${action(dark ? 'sun' : 'moon', dark ? 'Светлая тема' : 'Тёмная тема', 'data-action="theme"', 17)}
      ${action('settings', 'Настройки', 'data-action="settings"', 18)}</div>`;
  }
  function toolbar() {
    const { view, noteId, mine } = state;
    const name = view === 'note' ? titleOf(noteId) : mine ? sections.mine : sections[view];
    const favorite = state.favorites.includes(noteId);
    document.title = name + ' · Nervboard';
    byId('topbar').innerHTML = `
      ${mobile.matches || state.collapsed ? action('panel', 'Открыть меню', 'data-action="toggle" aria-expanded="false" aria-controls="sidebar"') : ''}
      <div class="nb-history">
        ${action('back', 'Назад', 'data-action="back"' + (!cursor ? ' disabled' : ''), 14)}
        ${action('forward', 'Вперёд', 'data-action="forward"' + (cursor === history.length - 1 ? ' disabled' : ''), 14)}
      </div>
      <div class="nb-path">
        ${['note', 'tasks', 'board'].includes(view) && !mine
          ? `<button class="nb-project nb-clip" data-action="project">${esc(state.project)}</button><i>${icon('forward', 12)}</i>` : ''}
        ${icon(view === 'note' ? 'file' : view === 'project' ? 'folder' : view === 'tasks' ? mine ? 'mine' : 'task' : view, 16)}
        ${view === 'note' ? titleLabel(noteId) : `<span class="nb-clip">${view === 'home' ? esc(state.name) : name}</span>`}
      </div>
      ${sidebar.hidden ? action('search', 'Поиск', 'data-action="search"', 18) : ''}
      ${view === 'note' ? `
        ${action('star', favorite ? 'Убрать из избранного' : 'Добавить в избранное', `data-action="star" aria-pressed="${favorite}"`, 17)}
        ${action('more', 'Меню страницы', 'popovertarget="page-menu"', 18)}` : ''}`;
    menu.innerHTML = `
      <button data-action="child">${icon('plus')}Добавить вложенную страницу</button>
      <button data-action="duplicate">${icon('copy')}Дублировать страницу</button>
      <button class="agent-compact-star" data-action="star">${icon('star')}${favorite ? 'Убрать из избранного' : 'Добавить в избранное'}</button>
      <button data-action="board">${icon('board')}Открыть доску</button>
      <button data-action="archivePage">${icon('archive')}В архив</button>
      <button data-action="trashPage">${icon('trash')}В корзину</button>`;
  }

  function revealDestination() {
    if (sidebar.hidden) return;
    const tree = byId('tree-list');
    const rows = tree.querySelectorAll('[aria-current=page]');
    const bounds = tree.getBoundingClientRect();
    // Оставляем видимую ссылку в избранном на месте. Иначе показываем страницу в её ветке.
    for (const row of rows) {
      const rect = row.getBoundingClientRect();
      if (rect.top >= bounds.top && rect.bottom <= bounds.bottom) return;
    }
    rows[rows.length - 1]?.scrollIntoView({block:'center'});
  }
  function layout() {
    sidebar.hidden = mobile.matches ? !mobileOpen : state.collapsed;
    byId('workspace').inert = mobile.matches && mobileOpen;
    byId('veil').hidden = !byId('workspace').inert;
    toolbar();
    revealDestination();
  }
  function toggleSidebar() {
    if (mobile.matches) mobileOpen = !mobileOpen;
    else state.collapsed = !state.collapsed;
    layout();
    save();
    const target = sidebar.hidden ? byId('topbar') : sidebar;
    target.querySelector('[data-action="toggle"]').focus();
  }
  function openAgent(options) {
    if (mobileOpen) toggleSidebar();
    NBAgent.open(options);
  }
  function render() {
    NBSettings.apply(state.prefs);
    tree();
    account();
    layout();
    content.replaceChildren();
    content.dataset.view = state.view;
    if (['home', 'project'].includes(state.view)) renderHome(content);
    if (['inbox', 'archive', 'trash'].includes(state.view)) NBStudio.render(content);
    if (state.view === 'note') renderEditor(content, findNote(state.noteId));
    if (state.view === 'tasks') NBTasks.render(content);
    if (state.view === 'board') renderBoard(content);
    NBAgent.pageChanged();
  }

  function theme() {
    state.prefs.theme = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
    NBSettings.apply(state.prefs);
    account();
    save();
  }
  function pagePaths(pages) {
    const notes = new Map(pages.map(note => [note.id, note]));
    const titleCounts = new Map();
    for (const note of pages) {
      const name = itemTitle(note);
      titleCounts.set(name, (titleCounts.get(name) || 0) + 1);
    }
    return function parentPath(id) {
      const path = [];
      for (let note = notes.get(id); note; note = notes.get(note.parent)) {
        const name = itemTitle(note);
        path.unshift(name);
        if (titleCounts.get(name) === 1) break;
      }
      return path.join(' › ');
    };
  }
  function search() {
    palette.innerHTML = `
      <div class="nb-query">${icon('search', 20)}
        <input type="search" role="combobox" aria-expanded="true" aria-autocomplete="list"
          aria-controls="results" aria-label="Поиск" placeholder="Поиск и команды">
        <button class="nb-icon" aria-label="Закрыть поиск" title="Закрыть поиск" data-dismiss><kbd>Esc</kbd></button>
      </div>
      <div class="nb-search-groups" role="group" aria-label="Искать среди">
        ${['Все', 'Страницы', 'Задачи', 'Команды'].map((name,i) =>
          `<button data-group="${['', 'Страница', 'Задача', 'Команда'][i]}" aria-pressed="${!i}">${name}</button>`).join('')}
      </div>
      <div id="results" role="listbox" aria-label="Результаты поиска"></div>
      <footer><kbd>↑ ↓</kbd>Выбрать <kbd>↵</kbd>Открыть</footer>`;
    const input = palette.querySelector('input');
    const results = byId('results');
    const parentPath = pagePaths(state.notes);
    const choices = [
      ...state.notes.map(n => ({
        name: itemTitle(n), mark: icon('file'), type: 'Страница', parent: parentPath(n.parent),
        blocks:n.blocks.map(b => plainText(b.text || '')),
        run(index) {
          go('note', n.id);
          if (index >= 0) NBNotes.reveal(index);
        }
      })),
      ...state.tasks.map(t => ({
        name: t.title, mark: NB.statusIcon(t.status), type: t.id, group: 'Задача',
        extra: [t.description,t.assignee,...t.tags].join(' ').trim(), run: () => NB.openTask(t.id)
      })),
      { name: 'NervBot', mark: NBAgent.mark(), type: 'Команда', extra: 'Помощник Поручение', run: commands.agent },
      ...[
        ['Студия', 'home', () => go('home')],
        ['Входящие', 'inbox', commands.inbox],
        [state.project, 'folder', commands.project],
        ['Архив', 'archive', commands.archive],
        ['Корзина', 'trash', commands.trash],
        ...Object.entries(NBTasks.modes).map(([mode, name]) => [name, mode, () => {
          if (state.view === 'tasks') {
            if (mobileOpen) toggleSidebar();
            return NBTasks.switchMode(content, mode);
          }
          state.mode = mode;
          go('tasks');
        }]),
        ['Новая страница', 'plus', () => newPage()],
        ['Новая задача', 'plus', () => NB.newTask()],
        ['Мои задачи', 'mine', () => go('tasks', 'mine')],
        ['Задачи', 'task', () => go('tasks')],
        ['Доска', 'board', () => go('board')],
        ['Настройки', 'settings', commands.settings],
        ['Сменить пространство', 'login', NBStudio.login],
        ['Сменить тему', 'sun', theme]
      ].map(([name, mark, run]) => ({ name, mark: icon(mark), type: 'Команда', run }))
    ];
    let position = 0, group = '';
    palette.querySelector('.nb-search-groups').onclick = event => {
      const button = event.target.closest('button');
      if (!button) return;
      group = button.dataset.group;
      for (const item of button.parentNode.children) item.setAttribute('aria-pressed', item === button);
      filter();
      input.focus();
    };
    function select(index) {
      const rows = results.querySelectorAll('button');
      input.removeAttribute('aria-activedescendant');
      if (!rows.length) return;
      rows[position]?.classList.remove('current');
      rows[position]?.setAttribute('aria-selected','false');
      position = (index + rows.length) % rows.length;
      rows[position].classList.add('current');
      rows[position].setAttribute('aria-selected','true');
      input.setAttribute('aria-activedescendant', rows[position].id);
      rows[position].scrollIntoView({ block: 'nearest' });
    }
    function filter() {
      const fold = value => value.toLowerCase().replaceAll('ё','е');
      const word = fold(input.value.trim());
      const hits = [];
      for (const c of choices) {
        if (group && group !== (c.group || c.type)) continue;
        const at = fold(c.name).indexOf(word);
        const type = fold(c.type);
        const rank = type === word ? 0 : at === 0 ? 1 : at > 0 ? 2 : type.includes(word) ? 3 : 4;
        if (rank < 4) hits.push({...c, rank});
        else (c.blocks || [c.extra]).forEach((block, index) => {
          if (block && fold(block).includes(word)) hits.push({...c, rank, index, block});
        });
      }
      hits.sort((a,b) => a.rank - b.rank);
      function match(name, page = false) {
        if (!word && page) return clippedTitle(name);
        const at = fold(name).indexOf(word);
        if (!word || at < 0) return esc(name);
        const full = page && name.length <= 120;
        const start = full ? 0 : Math.max(0, at - (mobile.matches ? 9 : 30));
        const end = at + word.length;
        const limit = full ? name.length : end + (mobile.matches ? 21 : 62);
        return (start ? '…' : '') + esc(name.slice(start,at)) + '<mark>' + esc(name.slice(at,end)) +
          '</mark>' + esc(name.slice(end,limit)) + (name.length > limit ? '…' : '');
      }
      results.innerHTML = hits.map((c, i) => `
        <button id="hit-${i}" data-index="${i}" role="option" aria-selected="false" tabindex="-1">
          ${c.mark}<span class="${word ? 'nb-found' : 'nb-clip'}">${match(c.name, c.type === 'Страница')}
          ${c.parent ? `<span class="nb-parent nb-clip" title="${esc(c.parent)}">${esc(c.parent)}</span>` : ''}
          ${c.block ? `<span class="nb-match">${match(c.block)}</span>` : ''}</span><small>${match(c.type)}</small>
        </button>`
      ).join('') || '<p>Совпадений нет. Попробуйте другое название или номер задачи.</p>';
      results.onclick = event => {
        const row = event.target.closest('button');
        if (!row) return;
        palette.close();
        const hit = hits[row.dataset.index];
        hit.run(hit.index);
      };
      select(0);
    }
    input.oninput = filter;
    input.onkeydown = event => {
      if (event.key === 'Enter' && !event.isComposing) {
        event.preventDefault();
        results.querySelector('.current')?.click();
      }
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
    const from = history[cursor], next = history[cursor + delta];
    if (!next) return;
    const preview = (delta < 0 ? from : next).fromPreview;
    function navigate() {
      if (delta > 0 && next.taskSource?.agent) NBAgent.close();
      rememberView();
      cursor += delta;
      const {view, noteId, mine} = next;
      Object.assign(state, {view, noteId, mine});
      if (view === 'note') state.view = pageLink(noteId)?.view || 'archive';
      if (next.tasks) NBTasks.restoreView(next.tasks);
      if (state.view === 'note') rememberPage(noteId);
      save();
      render();
      content.scrollTop = state.view === view ? next.scrollTop : 0;
      let target;
      if (next.tasks) target = NBTasks.returnToTask(content, next.tasks);
      if (delta < 0 && from.taskSource && !from.taskSource.agent) {
        if (state.view === 'inbox') target = NBStudio.eventButton(from.taskSource);
        if (state.view === 'note') {
          const index = findNote(noteId).blocks.indexOf(from.taskSource);
          target = content.querySelector(`.doc-block[data-index="${index}"] .doc-task`);
        }
        target?.scrollIntoView({block:'nearest'});
      }
      if (view === 'note' && state.view !== view) target = NBStudio.restoreButton({type:'Notes', id:noteId});
      if (next.libraryItem) target = NBStudio.restoreButton(next.libraryItem);
      if (next.boardItem) target = content.querySelector(`.board-item[data-id="${CSS.escape(next.boardItem)}"]`);
      if (delta < 0 && preview) target = content.querySelector('.studio-board');
      (target || content).focus({preventScroll:true});
      if (delta < 0 && from.taskSource?.agent) NBAgent.returnToResult(from.taskSource);
    }
    if (preview) return transitionBoard(navigate);
    navigate();
  }
  const commands = {
    home: () => go('home'),
    back: () => move(-1),
    forward: () => move(1),
    tasks: () => go('tasks'),
    mine: () => go('tasks', 'mine'),
    board: () => go('board'),
    inbox: () => go('inbox'),
    project: () => go('project'),
    archive: () => go('archive'),
    trash: () => go('trash'),
    archivePage: () => NBStudio.move('Notes', state.noteId, 'archived'),
    trashPage: () => NBStudio.move('Notes', state.noteId, 'trashed'),
    settings: () => NBSettings.open('appearance'),
    profile: () => NBSettings.open('profile'),
    create: () => NB.newTask(),
    agent: () => openAgent(),
    search,
    toggle: toggleSidebar,
    page: () => newPage(),
    child: () => newPage(state.noteId),
    duplicate: () => {
      const note = findNote(state.noteId);
      newPage(findNote(note.parent)?.id, note);
    },
    star: () => {
      toggle(state.favorites, state.noteId);
      tree();
      toolbar();
      revealDestination();
      const star = byId('topbar').querySelector('[data-action=star]');
      (star.offsetWidth ? star : byId('topbar').querySelector('[popovertarget=page-menu]')).focus();
    },
    theme: () => {
      theme();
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
    if (sheen.matches && state.prefs.motion) document.addEventListener('pointermove', trackLight, { passive: true });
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
    if ((event.ctrlKey || event.metaKey) && event.code === 'Comma') {
      event.preventDefault();
      commands.settings();
    }
    if (mobileOpen && event.key === 'Escape') toggleSidebar();
    if (!state.prefs.shortcuts) return;
    if ((event.ctrlKey || event.metaKey) && event.code === 'KeyK') {
      event.preventDefault();
      search();
    }
    if ((event.ctrlKey || event.metaKey) && event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      commands.create();
    }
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
    state, save, saveProposal, render, esc, plainText, icon, avatar, go, updateTitle, action,
    fresh, openAgent, openBoardPreview, newPage, pageLink, storedLink, itemTitle, pagePaths, updateTracking, tree, account, key, baseKey,
    statusIcon: NBTasks.statusIcon, openTask: NBTasks.open, openStoredTask, newTask: NBTasks.create
  };
  if (NBBoard.viewer()) return;
  render();
  NBAgent.init();
})();
