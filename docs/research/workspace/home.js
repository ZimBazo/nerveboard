function renderHome(root) {
  const { state, esc, icon, go, avatar, openTask, statusIcon, action } = NB;
  const project = state.view === 'project';
  const now = new Date();
  const today = Date.UTC(now.getFullYear(),now.getMonth(),now.getDate());
  const day = 86400000;
  const pages = state.recent.map(id => state.notes.find(note => note.id === id)).filter(Boolean);
  const all = state.tasks;
  const active = all.filter(task => task.status !== 'done');
  const done = all.length - active.length;
  const views = {
    progress: 'Ход проекта', dates: project ? 'Сроки' : 'Неделя', load: 'Загрузка',
    pages: project ? 'Страницы' : 'Продолжить', tasks: project ? 'Ближайшие задачи' : 'Задачи'
  };
  if (project) views.board = 'Доска';
  const visible = state.widgets[state.view] ??= Object.keys(views);
  const show = id => visible.includes(id);
  const covers = { spectrum:'Спектр', prism:'Призма', silver:'Серебро', none:'Без фона' };
  const cover = Object.hasOwn(covers, state.projectCover) ? state.projectCover : 'spectrum';
  const soonest = (a,b) => (a.due || 'z').localeCompare(b.due || 'z');
  const month = new Intl.DateTimeFormat('ru', { day:'numeric',month:'long',timeZone:'UTC' });
  const week = new Intl.DateTimeFormat('ru', { weekday:'short',timeZone:'UTC' });
  const range = new Intl.DateTimeFormat('ru', { weekday:'long',day:'numeric',month:'long',timeZone:'UTC' });

  const samples = state.notes.filter(note => !pages.includes(note)).sort((a, b) => (b.date || '').localeCompare(a.date || ''));
  const date = value => new Date(value).toLocaleDateString('ru', { timeZone: 'UTC', day: 'numeric', month: 'short' });
  const plural = new Intl.PluralRules('ru');

  function pageLink(note) {
    const recent = state.recent.includes(note.id);
    const cover = note.cover || 'none';
    const description = NB.plainText(note.blocks.find(b => b.kind === 'paragraph' && b.text)?.text || '');
    const count = new Set(note.blocks.filter(b => b.kind === 'task' && state.tasks.some(t => t.id === b.id)).map(b => b.id)).size;
    const taskWord = { one: 'задача', few: 'задачи', many: 'задач' }[plural.select(count)];
    const title = esc(note.title.trim() || 'Без названия');
    const preview = cover === 'none' && description ?
      `<b>${title}</b>${esc(description.slice(0, 140))}` : icon('file', 21);
    return `<button class="studio-page" data-open="${note.id}" data-variant="${cover}">
      <span class="studio-paper" aria-hidden="true">${preview}</span>
      <span class="studio-caption">
        <strong class="nb-clip" title="${title}">${title}</strong>
        <small>${recent ? '<span title="Недавно открыта">' + icon('recent', 13) + '</span>' : ''}
          ${date(note.date)}${count ? ' · ' + count + ' ' + taskWord : ''}</small>
      </span>
    </button>`;
  }
  function taskLink(task) {
    const title = esc(task.title);
    const dateLabel = task.due ? date(task.due) : task.start ? 'С ' + date(task.start) : 'Без срока';
    return `<button class="studio-task" data-task="${task.id}">
      ${statusIcon(task.status)}
      <span title="${title}">${title}
        <small>${task.id}${task.tags.length ? ' · ' + esc(task.tags.join(' · ')) : ''}</small></span>
      <time>${dateLabel}</time>${avatar(task.assignee)}
    </button>`;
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
  function section(id, body, extra = '') {
    return show(id) ? `<section class="studio-${id}-block">
      <div class="studio-section"><h2>${views[id]}</h2>${extra}</div>${body}
    </section>` : '';
  }
  function hero() {
    const background = cover === 'none' ? '' : studioBackground();
    const actions = `<div class="studio-actions">
      <button popovertarget="covers" aria-label="Выбрать фон" title="Выбрать фон">${icon('palette',18)}</button>
      <button class="studio-config" aria-label="Настроить виджеты" title="Настроить виджеты" popovertarget="widgets">${icon('filter',18)}</button>
    </div>`;
    if (!project) return `<header class="studio-date" data-cover="${cover}">
      ${background}
      <h1 class="studio-title">${month.format(today)}</h1>
      <span>${now.toLocaleDateString('ru',{weekday:'long'})}</span>
      <button class="studio-link" data-jump="project" title="${esc(state.project)}">
        ${icon('folder',17)}<span class="nb-clip">${esc(state.project)}</span>${icon('northeast',14)}
      </button>
      ${actions}
    </header>`;
    const heading = esc(state.project);
    return `<header class="studio-hero" data-cover="${cover}">
      ${background}
      <h1 class="studio-title" title="${heading}">${heading}</h1>
      <nav aria-label="Разделы проекта">
        <span class="studio-byline">${state.people.map(avatar).join('')}</span>
        <button data-jump="tasks">${icon('task')}Задачи</button>
        ${!show('dates') && !show('progress') ? `<button data-view="dates">${icon('roadmap')}Дорожная карта</button>` : ''}
        <button data-jump="board">${icon('board')}Доска</button>
      </nav>
      ${actions}
    </header>`;
  }
  function settings() {
    return `<div id="widgets" popover>
      <h3>Виджеты</h3>
      ${Object.entries(views).map(([id, name]) => `<label><input type="checkbox" data-widget="${id}" ${show(id) ? 'checked' : ''}>${name}</label>`).join('')}
    </div>
    <div id="covers" popover>
      <h3>Фон Студии и проекта</h3>${Object.entries(covers).map(([id,name]) =>
        `<button data-cover="${id}" aria-pressed="${id === cover}"><i aria-hidden="true"></i>${name}${id === cover ? icon('check') : ''}</button>`).join('')}
    </div>`;
  }
  const addPage = `<button data-jump="page" aria-label="Новая страница" title="Новая страница">${icon('plus',17)}</button>`;
  const taskAction = `<button data-jump="tasks">Все задачи ${icon('northeast',14)}</button>`;
  const empty = !all.length ? `<div class="studio-start">
    <button data-jump="create" class="nb-primary">${icon('plus')}Создать задачу</button>
    <button data-jump="page">${icon('file')}Написать заметку</button>
    <button data-jump="board">${icon('board')}Открыть доску</button></div>` : '';
  const documents = project ? state.notes : [...pages,...samples].slice(0,3);
  const pageBlock = section('pages', documents.map(pageLink).join('') || '<p>Здесь пока нет страниц.</p>',addPage);
  const team = show('load') ? `<button class="studio-team" data-view="load">
    <span>Загрузка ${icon('northeast',14)}</span>${load()}
  </button>` : '';
  function projectView() {
    const taskList = active.filter(t => t.due).sort(soonest).slice(0,8).map(taskLink).join('');
    const board = section('board', '<button class="studio-board" data-jump="board" aria-label="Открыть доску" data-prism></button>',
      `<button data-jump="board" title="Развернуть доску" aria-label="Развернуть доску">${icon('expand',15)}Развернуть</button>`);
    const gauge = show('progress') || show('dates') ? '<section class="project-orbit"></section>' : '';
    const deadlines = section('tasks',taskList || '<p>Нет незавершённых задач со сроком.</p>', taskAction);
    return `<div class="studio-columns">
      <div>${gauge}${deadlines}</div>
      <div>${board}${pageBlock}${team}</div>
    </div>`;
  }
  function desk() {
    const schedule = show('dates') || show('tasks') ? '<section class="studio-schedule"></section>' : '';
    const progress = show('progress') ? `<button class="studio-meter" data-view="progress">
      <span>Ход проекта ${icon('northeast',14)}</span>
      <strong>${done} из ${all.length} готово</strong>
      <i><b style="width:${all.length ? 100 * done / all.length : 0}%"></b></i></button>` : '';
    return `<div class="studio-columns">
      <div>${schedule}</div>
      <div>${pageBlock}${progress}${team}</div>
    </div>`;
  }

  root.innerHTML = `<article class="studio-home ${project ? 'studio-project' : 'studio-desk'}" data-cover="${cover}">
    ${hero()}${settings()}${empty}${project ? projectView() : desk()}
  </article>`;
  const orbit = root.querySelector('.project-orbit');
  if (orbit) renderOrbit(orbit, all, show('progress'), show('dates'));
  const schedule = root.querySelector('.studio-schedule');
  if (schedule) bindWeek(schedule);
  const board = root.querySelector('.studio-board');
  if (board) {
    if (NBBoard.data().items.length) {
      const preview = NBBoard.preview();
      preview.inert = true;
      board.append(preview);
    } else board.textContent = 'Открыть доску';
  }
  if (!schedule) NBPrism(board);
  const widgets = root.querySelector('#widgets');
  const checks = [...widgets.querySelectorAll('input')];
  for (const check of checks) {
    check.disabled = visible.length === 1 && check.checked;
    check.onchange = () => {
      state.widgets[state.view] = checks.filter(el => el.checked).map(el => el.dataset.widget);
      if (!project && !state.widgets.home.includes('dates') && state.agenda) state.agenda.selected = null;
      NB.save(true);
      renderHome(root);
      root.querySelector('#widgets').showPopover();
      root.querySelector('[data-widget="' + check.dataset.widget + '"]').focus();
    };
  }
  for (const button of root.querySelectorAll('#covers button')) {
    button.onclick = () => {
      state.projectCover = button.dataset.cover;
      NB.save(true);
      renderHome(root);
      root.querySelector('[popovertarget=covers]').focus({preventScroll:true});
    };
  }
  root.querySelector('article').addEventListener('click', event => {
    const button = event.target.closest('button');
    if (!button) return;
    const {jump, view, task, open, filterStatus} = button.dataset;
    if (task) return openTask(task);
    if (open) return go('note',open);
    if (jump === 'create') return NB.newTask();
    if (jump === 'page') return NB.newPage();
    if (jump === 'project') return go('project');
    if (jump === 'board') return button.closest('.studio-board-block') ? NB.openBoardPreview() : go('board');
    if (view === 'dates') state.mode = 'roadmap';
    if (view === 'load') {
      state.mode = 'list';
      state.group = 'assignee';
    }
    if (view === 'progress' || filterStatus) {
      state.mode = 'kanban';
      state.group = 'status';
    }
    if (view || filterStatus || jump === 'tasks') go('tasks', filterStatus && {status:filterStatus});
  });

  function bindWeek(container) {
    const monday = today - ((now.getDay() + 6) % 7) * day;
    let { start = monday, selected = null, mine = true } = state.agenda || {};
    if (!show('dates')) selected = null;

    function dayPlan(source, time) {
      const iso = new Date(time).toISOString().slice(0,10);
      const items = source.filter(task =>
        (task.start || task.due) <= iso && (task.due || task.start) >= iso);
      const due = items.filter(task => task.due === iso).length;
      const unit = { one:'срок', few:'срока', many:'сроков' }[plural.select(due)];
      return { time, items, due, summary:`${items.length} в плане · ${due} ${unit}` };
    }

    function bar({ time, items, due, summary }) {
      const slots = Array.from({length:5}, (_,i) => items[i]
        ? `<i class="${esc(items[i].status)}"></i>` : '<i></i>');
      return `<button data-day="${time}" aria-label="${range.format(time)}, ${summary}" aria-pressed="${time === selected}"
        ${time === today ? 'aria-current="date"' : ''} ${time === (selected ?? today) ? 'data-prism' : ''}>
        <small>${week.format(time)}${items.length > 5 ? `<b>+${items.length - 5}</b>` : ''}</small>
        <span class="week-date">${new Date(time).getUTCDate()}${due ? '<i class="week-due"></i>' : ''}</span>
        <span class="week-meter">${slots.join('')}</span>
        <span class="week-tip" aria-hidden="true">${summary}</span>
      </button>`;
    }

    function draw(change = '') {
      const source = active.filter(task => !mine || task.assignee === state.people[0]).sort(soonest);
      const dates = Array.from({length:7}, (_,i) => dayPlan(source, start + i*day));
      const chosen = dates.find(item => item.time === selected);
      const entries = chosen ? chosen.items : source;
      const reset = chosen || !dates.some(item => item.time === today);
      container.dataset.change = change;
      container.innerHTML = `<div class="studio-section"><h2>${mine ? 'Мои задачи' : 'Задачи команды'}</h2>
        <button data-scope>${icon(mine ? 'team' : 'mine',16)}${mine ? 'Вся команда' : 'Только мои'}</button></div>
        ${show('dates') ? `<div class="studio-dates">
          <div>${action('back','Предыдущая неделя','data-week="-1"')}
            <span aria-live="polite">${date(start)} – ${date(start + 6*day)}</span>
            ${action('forward','Следующая неделя','data-week="1"')}
            <button data-reset ${reset ? '' : 'disabled'}>Сегодня</button>
            <button data-view="dates" aria-label="Дорожная карта" title="Дорожная карта">${icon('roadmap',15)}Дорожная карта</button>
          </div><div class="studio-week">${dates.map(bar).join('')}</div></div>` : ''}
        ${show('tasks') || selected != null ? `<div class="studio-agenda">
          <div><span aria-live="polite">${chosen ? `<strong>${date(selected)}</strong> · ${chosen.summary}` : 'Все даты · ' + entries.length}</span>
            <button data-plan aria-label="Новая задача" title="Новая задача">${icon('plus',14)}Новая задача</button></div>
          ${entries.map(taskLink).join('') || '<p>Нет открытых задач' + (selected == null ? '.' : ' на этот день.') + '</p>'}
        </div>` : ''}`;
      NBPrism();
    }
    container.onpointerover = container.onfocusin = event => {
      const button = event.target.closest('[data-day]');
      if (button) button.toggleAttribute('data-below', button.getBoundingClientRect().top < root.getBoundingClientRect().top + 40);
    };
    container.onkeydown = event => {
      if (!event.target.matches('[data-day]') || event.altKey || event.metaKey || event.ctrlKey) return;
      const days = [...container.querySelectorAll('[data-day]')];
      const index = days.indexOf(event.target);
      const next = { ArrowLeft:index - 1, ArrowRight:index + 1, Home:0, End:6 }[event.key];
      if (next == null) return;
      event.preventDefault();
      days.at(next % days.length).focus();
    };
    container.onclick = event => {
      const el = event.target.closest('button');
      if (!el) return;
      if (el.hasAttribute('data-plan')) {
        const fields = {};
        if (selected != null) fields.due = new Date(selected).toISOString().slice(0,10);
        if (mine) fields.assignee = state.people[0];
        return NB.newTask(null,'',state.prefs.status,fields);
      }
      let focus;
      if (el.hasAttribute('data-scope')) {
        mine = !mine;
        focus = '[data-scope]';
      } else if (el.dataset.day) {
        const value = Number(el.dataset.day);
        selected = value === selected ? null : value;
        focus = '[data-day="' + value + '"]';
      } else if (el.dataset.week) {
        start += Number(el.dataset.week) * day * 7;
        selected = null;
        focus = '[data-week="' + el.dataset.week + '"]';
      } else if (el.hasAttribute('data-reset')) {
        selected = null;
        start = monday;
        focus = '[aria-current=date]';
      } else return;
      state.agenda = { start, selected, mine };
      NB.save();
      draw(el.dataset.week || (el.hasAttribute('data-scope') ? 'scope' : 'day'));
      container.querySelector(focus).focus({preventScroll:true});
    };
    draw();
  }
}

// Кромки и отражения двигаются вместе со своей поверхностью.
function studioBackground() {
  return `<div class="studio-background" aria-hidden="true">
    <svg viewBox="0 0 1200 220" preserveAspectRatio="none" xmlns="http://www.w3.org/2000/svg">
      <defs>
        <linearGradient id="glass-rim">
          <stop stop-color="var(--ice)" stop-opacity="0"/>
          <stop offset=".24" stop-color="var(--ice)" stop-opacity=".4"/>
          <stop offset=".41" stop-color="var(--violet)"/>
          <stop offset=".5" stop-color="var(--ice)"/>
          <stop offset=".55" stop-color="var(--glint)"/>
          <stop offset=".62" stop-color="var(--amber)"/>
          <stop offset=".7" stop-color="var(--rose)"/>
          <stop offset=".84" stop-color="var(--violet)" stop-opacity=".55"/>
          <stop offset="1" stop-color="var(--ice)" stop-opacity="0"/>
        </linearGradient>
        <linearGradient id="glass-face" gradientUnits="userSpaceOnUse" x1="530" y1="0" x2="907" y2="155">
          <stop stop-color="var(--ice)" stop-opacity="0"/>
          <stop offset=".32" stop-color="var(--violet)" stop-opacity=".1"/>
          <stop offset=".44" stop-color="var(--ice)" stop-opacity=".22"/>
          <stop offset=".5" stop-color="var(--glint)" stop-opacity=".55"/>
          <stop offset=".56" stop-color="var(--amber)" stop-opacity=".2"/>
          <stop offset=".71" stop-color="var(--rose)" stop-opacity="0"/>
          <stop offset=".93" stop-color="var(--ice)" stop-opacity=".22"/>
          <stop offset="1" stop-color="var(--ice)" stop-opacity="0"/>
        </linearGradient>
        <radialGradient id="glass-light" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1">
          <stop stop-color="var(--glint)"/>
          <stop offset=".12" stop-color="var(--ice)" stop-opacity=".56"/>
          <stop offset=".38" stop-color="var(--violet)" stop-opacity=".19"/>
          <stop offset="1" stop-color="var(--violet)" stop-opacity="0"/>
        </radialGradient>
        <radialGradient id="glass-arc" gradientUnits="userSpaceOnUse" gradientTransform="translate(623 -53) rotate(-16) scale(344 117)" cx="0" cy="0" r="1">
          <stop offset=".26" stop-color="var(--violet)" stop-opacity="0"/>
          <stop offset=".68" stop-color="var(--violet)" stop-opacity=".09"/>
          <stop offset=".81" stop-color="var(--ice)" stop-opacity=".14"/>
          <stop offset=".9" stop-color="var(--glint)" stop-opacity=".34"/>
          <stop offset=".95" stop-color="var(--amber)" stop-opacity=".51"/>
          <stop offset=".99" stop-color="var(--rose)" stop-opacity=".26"/>
          <stop offset="1" stop-color="var(--rose)" stop-opacity="0"/>
        </radialGradient>
        <radialGradient id="glass-fold" gradientUnits="userSpaceOnUse" gradientTransform="translate(569 217) rotate(-22) scale(439 109)" cx="0" cy="0" r="1">
          <stop offset=".37" stop-color="var(--violet)" stop-opacity="0"/>
          <stop offset=".7" stop-color="var(--violet)" stop-opacity=".07"/>
          <stop offset=".86" stop-color="var(--ice)" stop-opacity=".18"/>
          <stop offset=".92" stop-color="var(--glint)" stop-opacity=".15"/>
          <stop offset=".95" stop-color="var(--violet)" stop-opacity=".3"/>
          <stop offset=".964" stop-color="var(--ice)" stop-opacity=".67"/>
          <stop offset=".977" stop-color="var(--glint)" stop-opacity=".92"/>
          <stop offset=".985" stop-color="var(--amber)" stop-opacity=".67"/>
          <stop offset=".993" stop-color="var(--rose)" stop-opacity=".43"/>
          <stop offset=".995" stop-color="var(--rose)" stop-opacity="0"/>
          <stop offset=".999" stop-color="var(--ice)" stop-opacity=".22"/>
          <stop offset="1" stop-color="var(--ice)" stop-opacity="0"/>
        </radialGradient>
      </defs>
      <g class="studio-ribbon">
        <circle r="1" transform="translate(540 67) scale(507 164)" fill="url(#glass-light)" opacity=".28"/>
        <path fill="url(#glass-arc)" d="M0 -70H1100V250H0Z"/>
        <path fill="url(#glass-face)" d="M181 -58C534 188 652 149 978 -58Z"/>
        <path fill="none" stroke="url(#glass-rim)" d="M181 -58C534 188 652 149 978 -58" opacity=".6"/>
        <ellipse rx="347" ry="122" transform="translate(623 -53) rotate(-16)" fill="none" stroke="url(#glass-rim)" opacity=".55"/>
      </g>
      <g class="studio-ribbon">
        <path fill="url(#glass-face)" d="M94 211C532 211 601 15 743 42S964 208 1280 -71C997 85 896 134 763 71S486 184 94 211"/>
        <path fill="url(#glass-rim)" d="M94 211C532 211 601 15 743 42S964 208 1280 -71C964 212 890 82 743 48S532 211 94 211" opacity=".45"/>
        <path fill="none" stroke="url(#glass-rim)" d="M94 211C532 211 601 15 743 42S964 208 1280 -71"/>
        <path fill="none" stroke="url(#glass-rim)" d="M94 211C532 211 594 8 743 37S964 208 1280 -71" opacity=".39"/>
        <circle r="1" transform="translate(688 43) rotate(-11) scale(174 30)" fill="url(#glass-light)" opacity=".86"/>
      </g>
      <g class="studio-ribbon">
        <path fill="url(#glass-face)" d="M129 39C455 185 647 240 994 -85L1200 -47C729 218 393 185 129 39"/>
        <path fill="none" stroke="url(#glass-rim)" d="M129 39C455 185 647 240 994 -85"/>
        <path fill="url(#glass-fold)" d="M0 -70H1280V400H0Z"/>
        <ellipse rx="439" ry="109" transform="translate(560 212) rotate(-22)" fill="none" stroke="url(#glass-rim)" opacity=".66"/>
        <circle r="1" fill="url(#glass-light)" transform="translate(804 38) rotate(-10) scale(109 13)" opacity=".8"/>
      </g>
    </svg>
  </div>`;
}
