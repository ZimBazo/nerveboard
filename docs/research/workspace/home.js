function renderHome(root) {
  const { state, esc, icon, go, avatar, openTask, statusIcon } = NB;
  const today = new Date().toLocaleDateString('ru', { weekday: 'long', day: 'numeric', month: 'long' });
  const pages = state.recent.map(id => state.notes.find(note => note.id === id));
  const samples = state.notes.filter(note => !pages.includes(note)).sort((a, b) => (b.date || '').localeCompare(a.date || ''));
  const date = value => new Date(value).toLocaleDateString('ru', { timeZone: 'UTC', day: 'numeric', month: 'short' });
  const plural = new Intl.PluralRules('ru');

  function pageLink(note) {
    const recent = state.recent.includes(note.id);
    const cover = note.cover || 'none';
    const description = NB.plainText(note.blocks.find(b => b.kind === 'paragraph' && b.text)?.text || '');
    const count = new Set(note.blocks.filter(b => b.kind === 'task' && state.tasks.some(t => t.id === b.id)).map(b => b.id)).size;
    const taskWord = { one: 'задача', few: 'задачи', many: 'задач' }[plural.select(count)];
    return `<button class="studio-page" data-open="${note.id}" data-variant="${cover}" data-sheen>
      <span class="studio-paper" aria-hidden="true">${icon('file', 21)}</span>
      <span class="studio-caption">
        <strong class="nb-clip">${esc(note.title.trim() || 'Без названия')}</strong>
        <small>${recent ? '<span title="Недавно открыта">' + icon('recent', 13) + '</span>' : ''}
          ${date(note.date)}${count ? ' · ' + count + ' ' + taskWord : ''}</small>
      </span>
      <span class="studio-description">${esc(description || 'Без текста')}</span>
    </button>`;
  }
  function taskLink(task) {
    return `<button class="studio-task" data-task="${task.id}">
      ${statusIcon(task.status)}<small>${task.id}</small>
      <span class="nb-clip" title="${esc(task.title)}">${esc(task.title)}</span>
      <span class="studio-person">${avatar(task.assignee)}${esc(task.assignee || 'Не назначен')}</span>
      <time datetime="${task.due}">${date(task.due)}</time>
    </button>`;
  }

  const project = state.view === 'project';
  const all = state.tasks;
  const active = all.filter(task => task.status !== 'done');
  const dated = active.filter(task => task.due).sort((a, b) => a.due.localeCompare(b.due));
  const done = all.length - active.length;
  const pct = value => all.length ? 100 * value / all.length : 0;
  const views = { progress: 'Ход проекта', dates: 'Задачи по дням', load: 'Загрузка', pages: 'Страницы', tasks: 'Ближайшие задачи' };
  if (project) views.board = 'Доска';
  const visible = state.widgets[state.view] ??= Object.keys(views);
  function progress() {
    const count = status => all.filter(task => task.status === status).length;
    const a = pct(done);
    const b = a + pct(count('doing'));
    const c = b + pct(count('todo'));
    return `<div class="studio-progress">
      <div style="--a:${a}%;--b:${b}%;--c:${c}%"><strong>${Math.round(a)}%</strong></div>
      <span>${done} из ${all.length} готово<small>${count('doing')} в работе</small></span>
    </div>`;
  }
  function load() {
    const people = [...state.people];
    if (active.some(t => !t.assignee)) people.push('');
    const rows = people.map(person => ({ person, n: active.filter(t => t.assignee === person).length }));
    const max = Math.max(1, ...rows.map(row => row.n));
    return rows.map(({person,n}) => `<span class="studio-load">
      <span class="nb-clip" title="${esc(person)}">${esc(person.split(' ')[0] || 'Свободно')}</span>
      <i><b style="width:${100 * n / max}%"></b></i>${n}</span>`).join('');
  }
  function deadlines() {
    if (!dated.length) return '<p>Пока нет сроков</p>';
    const day = 86400000;
    const start = Math.min(...dated.map(t => Date.parse(t.start || t.due)));
    const step = Math.max(1, Math.floor((Date.parse(dated.at(-1).due) - start) / (day * 24)) + 1);
    const buckets = Array.from({length:24}, (_,i) => {
      const first = start + day * step * i;
      const last = first + day * (step - 1);
      const label = date(first) + (step > 1 ? ' – ' + date(last) : '');
      const n = dated.filter(t => Date.parse(t.due) >= first && Date.parse(t.start || t.due) <= last).length;
      return { label, n };
    });
    const max = Math.max(1, ...buckets.map(b => b.n));
    return `<div class="studio-dates">${buckets.map(({label,n}) =>
      `<i title="${label} · задач в плане ${n}" style="--h:${n * 100 / max}%" class="${n ? 'filled' : ''}"></i>`
    ).join('')}</div><div class="studio-range"><small>${date(start)}</small><small>${date(start + day * (step * 24 - 1))}</small></div>`;
  }
  function summary(key, html) {
    if (!visible.includes(key)) return '';
    return `<button class="studio-summary" data-view="${key}" data-sheen>
      <strong>${views[key]}${icon('northeast', 14)}</strong>${html}</button>`;
  }
  function block(id, contents, extra) {
    return visible.includes(id) ? `<section>
      <div class="studio-section"><h2>${views[id]}</h2>${extra}</div>${contents}
    </section>` : '';
  }
  const pageList = project ? `<div class="studio-docs">${state.notes.map(n =>
    `<button data-open="${n.id}">${icon('file')}<span class="nb-clip">${esc(n.title || 'Без названия')}</span>${icon('forward',13)}</button>`).join('')}</div>` :
    `<div class="studio-pages">${[...pages, ...samples].slice(0,3).map(pageLink).join('')}</div>`;
  const pageBlock = block('pages', state.notes.length ? pageList : '<p>Здесь пока нет страниц.</p>',
    '<button class="studio-all" data-jump="page">' + icon('plus',14) + 'Новая страница</button>');
  const boardBlock = block('board', '<button class="studio-board" data-jump="board" aria-label="Открыть доску"></button>', icon('northeast'));
  const taskBlock = block('tasks', dated.slice(0,project ? 8 : 4).map(taskLink).join('') || '<p>Нет незавершённых задач со сроком.</p>',
    '<button class="studio-all" data-jump="tasks">Все задачи ' + icon('northeast',14) + '</button>');
  root.innerHTML = `<article class="studio-home ${project ? 'studio-project' : ''}">
    <header>
      <div class="studio-section">
        <h1>${esc(project ? state.project : state.name)}</h1>
        <button class="studio-config" aria-label="Настроить виджеты" title="Настроить виджеты" popovertarget="widgets">${icon('filter',18)}</button>
      </div>
      ${project ? `<div class="studio-jump">
        <button data-jump="tasks">${icon('task')}Задачи</button><button data-jump="board">${icon('board')}Доска</button>
        <button data-jump="roadmap">${icon('roadmap')}Дорожная карта</button></div>` : `<p>${today}</p>`}
      <div id="widgets" popover>
        <h3>Виджеты</h3>
        ${Object.entries(views).map(([id, name]) => `<label><input type="checkbox" data-widget="${id}" ${visible.includes(id) ? 'checked' : ''}>${name}</label>`).join('')}
      </div>
    </header>
    ${all.length ? `<div class="studio-stats">
      ${summary('progress',progress())}${summary('dates',deadlines())}${summary('load',load())}
    </div>` : `<div class="studio-start"><h2>С чего начнём?</h2>
      <button data-jump="page">${icon('file')}Написать заметку</button>
      <button data-jump="create">${icon('plus')}Создать задачу</button>
      <button data-jump="board">${icon('board')}Открыть доску</button></div>`}
    ${project ? `<div class="studio-assets">${boardBlock}${pageBlock}</div>` : pageBlock}
    ${taskBlock}
  </article>`;
  const board = root.querySelector('.studio-board');
  if (board) {
    if (NBBoard.data().items.length) {
      const preview = NBBoard.preview();
      preview.inert = true;
      board.append(preview);
    } else board.textContent = 'Открыть доску';
  }
  const widgets = root.querySelector('#widgets');
  const checks = [...widgets.querySelectorAll('input')];
  for (const check of checks) {
    check.disabled = visible.length === 1 && check.checked;
    check.onchange = () => {
      state.widgets[state.view] = checks.filter(el => el.checked).map(el => el.dataset.widget);
      NB.save(true);
      renderHome(root);
      root.querySelector('#widgets').showPopover();
      root.querySelector('[data-widget="' + check.dataset.widget + '"]').focus();
    };
  }
  for (const button of root.querySelectorAll('[data-jump], [data-view]')) {
    button.onclick = () => {
      const page = button.dataset.jump;
      if (page === 'create') return NB.newTask();
      if (page === 'page') return NB.newPage();
      if (page === 'board') return go('board');
      if (page === 'roadmap' || button.dataset.view === 'dates') state.mode = 'roadmap';
      if (button.dataset.view === 'load') {
        state.mode = 'list';
        state.group = 'assignee';
      }
      if (button.dataset.view === 'progress') {
        state.mode = 'kanban';
        state.group = 'status';
      }
      go('tasks');
    };
  }
  for (const button of root.querySelectorAll('[data-open]')) {
    button.onclick = () => go('note', button.dataset.open);
  }
  for (const button of root.querySelectorAll('[data-task]')) {
    button.onclick = () => openTask(button.dataset.task);
  }
}
