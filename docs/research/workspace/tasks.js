(() => {
  const labels = { backlog: 'Бэклог', todo: 'К выполнению', doing: 'В работе', done: 'Готово' };
  const modes = { kanban: 'Канбан', list: 'Список', roadmap: 'Дорожная карта' };
  const sheet = document.getElementById('task-sheet');
  let filter = '';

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
      id: 'ЗАП-' + (i + 1), title, status, assignee, start, due, description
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
  function taskSheet(task, creating, callback) {
    const { state, esc, action, icon } = NB;
    const assignees = Object.fromEntries(state.people.map(name => [name, name]));
    const sources = state.notes.filter(n => n.blocks.some(block => block.kind === 'task' && block.id === task.id));
    sheet.classList.toggle('creating', creating);
    sheet.setAttribute('aria-label', creating ? 'Новая задача' : 'Карточка задачи ' + task.id);
    sheet.innerHTML = `
      <form>
        <header>
          <span id="task-mark">${statusIcon(task.status)}</span>
          <h2 tabindex="-1" ${creating ? '' : 'autofocus'}>${creating ? 'Новая задача' : esc(task.id)}</h2>
          ${action('close', 'Закрыть карточку', 'type="button" data-dismiss')}
        </header>
        <section>
          <textarea name="title" aria-label="Название" rows="1" placeholder="Название задачи" required ${creating ? 'autofocus' : ''}>${esc(task.title)}</textarea>
          <textarea name="description" aria-label="Описание" placeholder="Добавить описание" rows="2">${esc(task.description)}</textarea>
          <div class="task-fields">
            <label>Статус<select name="status">${options(labels, task.status)}</select></label>
            <label>Исполнитель<select name="assignee">${options({'': 'Не назначен', ...assignees}, task.assignee)}</select></label>
            <label>Начало<input type="date" name="start" value="${esc(task.start)}"></label>
            <label>Срок<input type="date" name="due" value="${esc(task.due)}"></label>
          </div>
          ${sources.length ? `<div class="task-sources"><h3>На страницах</h3>${sources.map(n =>
            `<button type="button" data-source="${n.id}">${icon('file')}${esc(n.title || 'Без названия')}</button>`
          ).join('')}</div>` : ''}
        </section>
        <footer>
          <button type="button" data-dismiss>Отмена</button>
          <button type="submit" class="nb-primary">${creating ? 'Создать задачу' : 'Сохранить'}</button>
        </footer>
      </form>`;
    const form = sheet.querySelector('form');
    const { title, start, due, status } = form.elements;
    function fit(text) {
      text.style.height = 'auto';
      text.style.height = text.scrollHeight + 'px';
    }
    const initial = [...new FormData(form).values()].join('\n');
    form.oninput = event => {
      if (event.target.tagName === 'TEXTAREA') fit(event.target);
      document.getElementById('task-mark').innerHTML = statusIcon(status.value);
      const dirty = [...new FormData(form).values()].join('\n') !== initial;
      form.querySelectorAll('[data-source]').forEach(button => {
        button.disabled = dirty;
        button.title = dirty ? 'Сначала сохраните изменения' : '';
      });
    };
    form.querySelectorAll('[data-source]').forEach(button => {
      button.onclick = () => {
        sheet.close();
        NB.go('note', button.dataset.source);
      };
    });
    title.onkeydown = event => {
      if (event.key === 'Enter' && !event.isComposing) {
        event.preventDefault();
        form.requestSubmit();
      }
    };
    title.oninput = () => title.setCustomValidity(title.value.trim() ? '' : 'Укажите название задачи');
    title.oninput();
    start.oninput = () => { due.min = start.value; };
    start.oninput();
    form.onsubmit = event => {
      event.preventDefault();
      Object.assign(task, Object.fromEntries(new FormData(form)));
      task.title = task.title.trim();
      if (creating) state.tasks.push(task);
      sheet.close();
      if (callback) callback(task.id);
      NB.save();
      NB.render();
      const link = document.querySelector(`#content [data-task-id="${task.id}"], #content [data-task="${task.id}"]`);
      (link || document.querySelector('#content select') || document.getElementById('content')).focus();
    };
    sheet.showModal();
    sheet.scrollTop = 0;
    form.querySelectorAll('textarea').forEach(fit);
  }
  function open(id) {
    taskSheet(NB.state.tasks.find(task => task.id === id), false);
  }
  function create(callback, title = '', status = 'todo') {
    const { state } = NB;
    const assignee = state.view === 'tasks' && state.mine ? state.people[0] : '';
    taskSheet({ id: 'ЗАП-' + (state.tasks.length + 1), title, status, assignee }, true, callback);
  }

  window.NBTasks = { seed, modes, statusIcon, open, create, render };
  function render(root) {
    const { state, icon, action, avatar, esc } = NB;
    const all = state.mine ? state.tasks.filter(t => t.assignee === state.people[0]) : state.tasks;
    const tasks = filter ? all.filter(t => filter === t.status) : all;
    function line(task, draggable = false) {
      return `<button class="task-row ${task.status}" data-task="${task.id}" draggable="${draggable}">
        ${statusIcon(task.status)}<span class="task-id">${task.id}</span>
        <span class="task-title">${esc(task.title)}</span>
        <span class="task-date">${task.due ? icon('calendar', 14) + date(task.due) : 'Без срока'}</span>
        ${avatar(task.assignee)}
      </button>`;
    }
    function group(status) {
      const rows = tasks.filter(t => t.status === status);
      return `<section class="task-group ${status}" data-status="${status}">
        <h3>${statusIcon(status)}${labels[status]}<small>${rows.length}</small>
          ${action('plus', 'Добавить в «' + labels[status] + '»', `data-create="${status}"`)}
        </h3>
        ${rows.map(t => line(t, state.mode === 'kanban')).join('')}
        ${rows.length ? '' : `<button class="empty-task" data-create="${status}">${icon('plus')}Добавить задачу</button>`}
      </section>`;
    }
    const visible = filter ? [filter] : Object.keys(labels);
    root.innerHTML = `
      <header class="task-overview">
        <h1>${state.mine ? 'Мои задачи' : 'Задачи'}</h1>
        ${progress(all)}
      </header>
      <div class="task-toolbar">
        <div>${Object.entries(modes).map(([key, text]) =>
          `<button data-mode="${key}" aria-pressed="${state.mode === key}">${icon(key, 15)}${text}</button>`).join('')}
        </div>
        <label>${icon('filter', 15)}<select aria-label="Фильтр по статусу">${options({ '': 'Все статусы', ...labels }, filter)}</select></label>
        <button class="nb-primary" data-create="${filter || 'todo'}">${icon('plus', 15)}Новая задача</button>
      </div>
      <div class="task-${state.mode}">
        ${state.mode === 'roadmap' ? roadmap(tasks) : visible.map(group).join('')}
      </div>`;
    const toolbar = root.querySelector('.task-toolbar');
    toolbar.querySelector('select').onchange = event => {
      filter = event.target.value;
      render(root);
      root.querySelector('select').focus();
    };
    toolbar.querySelectorAll('[data-mode]').forEach(button => {
      button.onclick = () => {
        state.mode = button.dataset.mode;
        NB.save();
        render(root);
        root.querySelector('[aria-pressed=true]').focus();
      };
    });
    root.querySelectorAll('[data-create]').forEach(button => {
      button.onclick = () => create(null, '', button.dataset.create);
    });
    root.querySelectorAll('[data-task]').forEach(button => {
      button.onclick = () => open(button.dataset.task);
      button.ondragstart = event => event.dataTransfer.setData('application/x-nb-task', button.dataset.task);
    });
    root.querySelectorAll('.task-kanban .task-group').forEach(column => {
      column.ondragover = event => {
        if (!event.dataTransfer.types.includes('application/x-nb-task')) return;
        event.preventDefault();
        column.classList.add('accept');
      };
      column.ondragleave = event => {
        if (!column.contains(event.relatedTarget)) column.classList.remove('accept');
      };
      column.ondrop = event => {
        event.preventDefault();
        const task = state.tasks.find(t => t.id === event.dataTransfer.getData('application/x-nb-task'));
        if (!task) return;
        task.status = column.dataset.status;
        NB.save();
        render(root);
      };
    });
  }
  function date(value) {
    return new Date(value).toLocaleDateString('ru', { timeZone: 'UTC', day: 'numeric', month: 'short' });
  }
  function progress(tasks) {
    if (!tasks.length) return '';
    const count = status => tasks.filter(t => t.status === status).length;
    const summary = Object.keys(labels).reverse().map(status => labels[status] + ' · ' + count(status)).join('\n');
    const segments = Object.keys(labels).reverse().map(status => {
      const width = 100 * count(status) / tasks.length;
      return width ? `<i class="${status}" style="width:${width}%"></i>` : '';
    }).join('');
    return `<div class="task-summary" title="${summary}">
      <span class="task-meter" role="img" aria-label="${summary}">${segments}</span>
      Готово ${count('done')} из ${tasks.length}
    </div>`;
  }
  function roadmap(tasks) {
    if (!tasks.length) return '<p>Нет задач с этим статусом. Измените фильтр или создайте задачу.</p>';
    const day = 86400000;
    const dates = tasks.flatMap(task => [task.start, task.due]).filter(Boolean).sort();
    const now = new Date();
    const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
    const min = dates.length ? Date.parse(dates[0]) - day : today - 3 * day;
    const end = dates.length ? Date.parse(dates.at(-1)) : today;
    const range = Math.max(8 * day, end - min + 2 * day);
    const position = day => ((Date.parse(day) - min) / range) * 100;
    const marker = (today - min + day / 2) / range * 100;
    const ticks = Array.from({ length: 8 }, (_, i) => {
      const value = min + Math.floor(i * range / day / 8) * day;
      return `<span>${date(value)}</span>`;
    }).join('');
    const rows = [...tasks].sort((a, b) => (a.start || a.due || 'z').localeCompare(b.start || b.due || 'z'));
    const startDate = date(min);
    const endDate = date(min + range - day);
    return `<div class="dates">
        <strong>${startDate} – ${endDate}</strong><div class="task-axis">${ticks}</div>
      </div>
      <div class="timeline">
      <div class="task-grid">${marker > 0 && marker < 100 ?
        `<span class="today" title="Сегодня, ${date(today)}" style="left:${marker}%"></span>` : ''}</div>
      ${rows.map(t => {
        const interval = t.start && t.due;
        const start = position(t.start || t.due);
        const width = position(t.due) - start + 100 * day / range;
        const period = [t.start, t.due].filter(Boolean).map(date).join(' – ') || 'Без дат';
        const label = NB.esc(t.title);
        const tooltip = [t.id, label, labels[t.status], period, t.assignee].filter(Boolean).join('\n');
        return `<button class="task-row ${t.status}" data-task="${t.id}" title="${tooltip}">
          <span class="track-label">
            ${statusIcon(t.status)}
            <span class="nb-clip">${label}<small>${period}</small></span>
          </span>
          <span class="task-track">${Number.isFinite(start) ?
            `<span class="period ${interval ? '' : 'milestone'}" style="left:${start}%;width:${interval ? width : 0}%">
              ${interval ? `<span>${t.id}</span>${NB.avatar(t.assignee)}` : ''}
            </span>` : ''}</span>
        </button>`;
      }).join('')}</div>`;
  }
})();
