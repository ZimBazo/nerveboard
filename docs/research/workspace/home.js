function renderHome(root) {
  const { state, esc, icon, go, avatar, openTask, statusIcon } = NB;
  const today = new Date().toLocaleDateString('ru', { weekday: 'long', day: 'numeric', month: 'long' });
  const pages = state.recent.map(id => state.notes.find(note => note.id === id));
  const samples = state.notes.filter(note => !pages.includes(note)).sort((a, b) => (b.date || '').localeCompare(a.date || ''));
  const tasks = state.tasks.filter(t => t.due && t.status !== 'done')
    .sort((a, b) => a.due.localeCompare(b.due)).slice(0, 4);
  const date = value => new Date(value).toLocaleDateString('ru', { timeZone: 'UTC', day: 'numeric', month: 'short' });
  const plural = new Intl.PluralRules('ru');

  function pageLink(note) {
    const recent = state.recent.includes(note.id);
    const cover = note.cover || 'none';
    const description = NB.plainText(note.blocks.find(b => b.kind === 'paragraph' && b.text)?.text || '');
    const count = new Set(note.blocks.filter(b => b.kind === 'task').map(b => b.id)).size;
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

  root.innerHTML = `<article class="studio-home">
    <header>
      <h1>Студия</h1>
      <p>${today}</p>
    </header>
    <section>
      <h2>Страницы</h2>
      <div class="studio-pages">${[...pages, ...samples].slice(0, 3).map(pageLink).join('')}</div>
    </section>
    <section>
      <div class="studio-section"><h2>Ближайшие задачи</h2>
        <button class="studio-all">Все задачи ${icon('northeast', 14)}</button>
      </div>
      ${tasks.map(taskLink).join('') || '<p>Нет незавершённых задач со сроком.</p>'}
    </section>
  </article>`;
  for (const button of root.querySelectorAll('[data-open]')) {
    button.onclick = () => go('note', button.dataset.open);
  }
  for (const button of root.querySelectorAll('[data-task]')) {
    button.onclick = () => openTask(button.dataset.task);
  }
  root.querySelector('.studio-all').onclick = () => go('tasks');
}
