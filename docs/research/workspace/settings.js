(() => {
  const dialog = document.getElementById('settings');
  const systemLight = matchMedia('(prefers-color-scheme: light)');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const accents = {
    silver: ['Серебро', '#ededef', '#27272c'],
    violet: ['Ирис', '#b5a1ff', '#5c3cc6'],
    blue: ['Лазурь', '#79b8ff', '#155bb3'],
    teal: ['Нефрит', '#6edbb9', '#046549'],
    amber: ['Янтарь', '#f6bc74', '#874710'],
    rose: ['Коралл', '#ff938c', '#b63840']
  };
  const defaults = demo => ({
    theme: 'dark', accent: 'silver', density: 'normal', font: 'system', motion: true,
    wide: false, spellcheck: true, cover: true, grid: true, snap: true,
    shortcuts: true, events: true, badges: true, quiet: false, sound: false,
    assign: false, status: 'todo', role: demo ? 'Дизайнер' : '', preview: true, botPosition: 'sidebar'
  });
  function apply(prefs) {
    const html = document.documentElement;
    const dark = prefs.theme === 'system' ? !systemLight.matches : prefs.theme === 'dark';
    html.dataset.theme = dark ? 'dark' : 'light';
    html.dataset.motion = prefs.motion && !reduced.matches ? 'on' : 'off';
    html.dataset.density = prefs.density;
    html.dataset.font = prefs.font;
    const color = accents[prefs.accent][dark ? 1 : 2];
    html.style.setProperty('--accent', color);
    html.style.setProperty('--primary', color);
    html.style.setProperty('--tint', 'color-mix(in srgb, var(--accent) 13%, var(--bg))');
    NB.updateTracking();
  }
  const groups = {
    'Пользователь': ['profile', 'account'],
    'Приложение': ['appearance', 'editor', 'board', 'tasks', 'keys', 'notifications'],
    'Расширения': ['bot', 'mods', 'integrations'],
    'Система': ['network', 'data'],
    'Компания': ['members', 'teams']
  };
  const pages = {
    profile: ['Профиль', 'profile', [
      ['name', 'Отображаемое имя', 'text', 'Имя в меню, карточках и списке команды.'],
      ['role', 'Должность', 'text', 'Отображается в профиле команды.'],
      ['login', 'Сменить пространство', 'action', 'Открыть другое демо или создать пространство.']
    ]],
    account: ['Аккаунт и безопасность', 'lock', [
      ['login', 'Сменить пространство', 'action', 'Войти в демо или создать своё локальное пространство.'],
      ['', 'Устройства и сеансы', null, 'В макете используется только этот браузер. Управление паролем и сеансами доступно в клиенте с сервером.']
    ]],
    appearance: ['Оформление', 'palette', [
      ['theme', 'Тема', { dark: 'Тёмная', light: 'Светлая', system: 'Системная' }],
      ['accent', 'Цвет акцента', accents],
      ['density', 'Плотность', { normal: 'Обычная', compact: 'Компактная' }, 'Интервалы в меню и списках.'],
      ['font', 'Шрифт текста', { system: 'Системный', serif: 'С засечками', mono: 'Моноширинный' }, 'Для заметок и их предпросмотра.'],
      ['motion', 'Анимации', true, 'Движение фона, переходы и блики. Учитываем настройки движения в системе.']
    ]],
    editor: ['Редактор', 'pen', [
      ['wide', 'Широкая страница', true, 'Больше места для таблиц и широких блоков.'],
      ['spellcheck', 'Проверка орфографии', true, 'Использовать словарь браузера при вводе.'],
      ['cover', 'Обложки страниц', true, 'Скрытие сохраняет выбранную обложку.']
    ]],
    board: ['Доска', 'board', [
      ['grid', 'Сетка на холсте', true, 'Точки помогают оценить масштаб.'],
      ['snap', 'Привязка к сетке', true, 'Выравнивать объекты при перемещении.']
    ]],
    tasks: ['Задачи', 'task', [
      ['mode', 'Вид задач', NBTasks.modes, 'Последний выбранный вид запоминается.'],
      ['status', 'Статус новых задач', { backlog: 'Бэклог', todo: 'К выполнению', doing: 'В работе' }, 'При создании из меню или заметки.'],
      ['assign', 'Назначать мне', true, 'Для новых задач без заданного исполнителя.'],
      ['preview', 'Подсказки на дорожной карте', true, 'Показывать подробности при наведении.']
    ]],
    keys: ['Горячие клавиши', 'keys', [
      ['shortcuts', 'Быстрые команды', true, 'Поиск, задачи и инструменты доски.'],
      ['', 'Поиск и команды', 'kbd', '⌘ K'], ['', 'Новая задача', 'kbd', '⌘ ↵'],
      ['', 'Настройки', 'kbd', '⌘ ,'], ['', 'Закрыть окно', 'kbd', 'Esc'],
      ['', 'Связи задачи', 'kbd', 'Удерживать G'],
      ['', 'Команды редактора', 'kbd', '/'],
      ['', 'Ссылка на задачу в пустой строке', 'kbd', '@'],
      ['', 'Перенос в канбане и сдвиг дат', 'kbd', 'Alt ← →'],
      ['', 'Вся доска или выделение', 'kbd', '0 / 1']
    ]],
    notifications: ['Уведомления', 'bell', [
      ['events', 'События задач', true, 'Добавлять изменения задач во входящие.'],
      ['badges', 'Счётчик непрочитанных', true, 'Показывать число событий в меню.'],
      ['sound', 'Звук уведомлений', true, 'Короткий сигнал при новом событии.'],
      ['quiet', 'Режим тишины', true, 'Отключает звук и счётчик. События остаются во входящих.']
    ]],
    bot: ['NervBot', 'bot', [
      ['botPosition', 'Расположение кнопки', { sidebar: 'В боковом меню', floating: 'Плавающая кнопка' }, 'Плавающая кнопка появится справа внизу.'],
      ['bot-new', 'Открыть NervBot', 'action', 'Проверьте сроки, найдите блокировки или попросите сводку проекта.'],
      ['bot-history', 'История поручений', 'action', 'Вернитесь к результатам и предложениям, которые ещё ждут решения.'],
      ['', 'Выбор источников', null, 'Выделите фрагмент заметки, выберите стикер или откройте задачу. Кнопка NervBot передаст помощнику выбранный материал.'],
      ['', 'Подтверждение изменений', null, 'Проверьте каждый пункт перед применением. Правки открытой карточки попадут в задачу только после сохранения.'],
      ['', 'Локальные данные', null, 'Здесь работают встроенные правила без нейросети и ключей API. Поручения сохраняются в этом браузере и входят в снимок пространства.']
    ]],
    mods: ['Моды', 'mods', [
      ['', 'Локальные расширения', null, 'Для установки выберите папку модов в клиенте macOS и проверьте разрешения пакета. В этом файле моды не запускаются.']
    ]],
    integrations: ['Интеграции', 'link', [
      ['', 'Внешние сервисы', null, 'В автономном макете подключения отключены. Можно выгрузить снимок пространства вручную.'],
      ['export', 'Скачать снимок', 'action', 'JSON с заметками, задачами и доской.']
    ]],
    network: ['Подключение', 'link', [
      ['', 'Сервер', null, 'Локальная демонстрация с диска. Проверка адреса сервера доступна в клиенте.'],
      ['', 'Синхронизация', null, 'Данные остаются в этом браузере. Другие участники не видят изменений.']
    ]],
    data: ['Данные', 'data', [
      ['export', 'Скачать снимок', 'action', 'JSON с содержимым текущего пространства и настройками.'],
      ['recent', 'Очистить историю страниц', 'action', 'В Студии останутся страницы, отсортированные по дате.']
    ]],
    members: ['Участники и роли', 'team', [
      ['', 'Права компании', null, 'В демо роли показаны для примера. Доступом участников управляет сервер.']
    ]],
    teams: ['Команды и приглашения', 'folder', [
      ['workspace', 'Название пространства', 'text', 'Отображается на стартовой странице.'],
      ['project', 'Название проекта', 'text', 'Видно в меню и заголовке проекта.'],
      ['', 'Приглашения', null, 'В демо приглашения не отправляются. Для совместной работы нужен сервер команды.']
    ]]
  };
  let draft;
  systemLight.onchange = reduced.onchange = () => {
    apply(dialog.open ? draft : NB.state.prefs);
    if (dialog.isConnected && !dialog.open) NB.account();
  };
  function open(section) {
    const { state, icon, esc, avatar } = NB;
    if (section === 'bot' && !window.NBAgent) section = 'appearance';
    const previous = document.activeElement;
    const original = {
      ...state.prefs, name: state.people[0], mode: state.mode, workspace: state.name, project: state.project
    };
    draft = { ...original };
    const narrow = matchMedia('(max-width: 760px)');
    dialog.innerHTML = `
      <aside>
        <div class="pref-nav">
          <h2>Настройки</h2>
          <label class="pref-search">${icon('search', 16)}<input type="search" placeholder="Поиск настроек" aria-label="Поиск настроек"></label>
          <nav aria-label="Разделы настроек"></nav>
        </div>
      </aside>
      <div class="pref-main">
        <div class="pref-inner">
          <button class="pref-back">${icon('back')}Настройки</button>
          <section></section>
        </div>
      </div>
      <button class="pref-close" aria-label="Закрыть настройки">${icon('close', 18)}<small>Esc</small></button>
      <div class="pref-footer" hidden>
        <span role="status">Есть изменения</span>
        <button data-cancel>Отмена</button>
        <button class="nb-primary" data-apply>Сохранить</button>
      </div>
      <dialog class="pref-confirm" aria-label="Несохранённые изменения">
        <h2>Закрыть без сохранения?</h2>
        <p>Изменения настроек будут отменены.</p>
        <button data-discard>Отменить изменения</button>
        <button class="nb-primary" data-continue>Продолжить</button>
      </dialog>`;
    const find = s => dialog.querySelector(s);
    const nav = find('nav'), box = find('section'), query = find('input'), footer = find('.pref-footer');
    const confirm = find('.pref-confirm');
    const dirty = () => Object.keys(original).some(k => draft[k] !== original[k]);
    const mobile = show => dialog.classList.toggle('show-page', show);
    mobile(section === 'profile');
    function drawNav() {
      const q = query.value.trim().toLowerCase().replaceAll('ё', 'е');
      nav.innerHTML = Object.entries(groups).map(([group, ids]) => {
        const links = ids.map(id => {
          if (id === 'bot' && !window.NBAgent) return '';
          const [name, symbol, fields] = pages[id];
          const matches = s => s.toLowerCase().replaceAll('ё', 'е').includes(q);
          const match = fields.find(([,title,options,hint]) =>
            matches([title, hint, ...(typeof options === 'object' ? Object.values(options || {}) : [])].join(' ')));
          const parameter = !(matches(name) || matches(group));
          if (parameter && !match) return '';
          return `<button data-section="${id}" data-field="${parameter ? match[0] : ''}"
            ${id === section ? 'aria-current="page"' : ''}>${id === 'bot' ? NBAgent.mark() : icon(symbol, 17)}
            <span>${name}${parameter ? '<small>' + match[1] + '</small>' : ''}</span></button>`;
        }).join('');
        return links && '<h3>' + group + '</h3>' + links;
      }).join('') || '<p>Нет совпадений</p>';
    }
    function preview() {
      const date = new Date().toLocaleDateString('ru', { day:'numeric', month:'long' });
      const nearby = state.tasks.filter(t => t.status !== 'done')
        .sort((a,b) => (a.due || 'z').localeCompare(b.due || 'z')).slice(0,2);
      const note = state.notes.find(n => n.id === state.recent[0]) || state.notes[0];
      return `<div class="pref-preview" role="img" aria-label="Предпросмотр Студии">
        <div class="pref-window">
          <div>
            <span>${icon('home', 13)}Студия</span>
            <span>${icon('inbox', 13)}Входящие</span>
            <span>${icon('task', 13)}Задачи</span>
            <span>${icon('board', 13)}Доска</span>
          </div>
          <main>
            <strong>${date}</strong>
            ${note ? `<span class="pref-sample">${icon('file',14)}<b class="nb-clip">${esc(note.title || 'Без названия')}</b></span>` : ''}
            ${nearby.map(task => `<span>${NB.statusIcon(task.status)}<b class="nb-clip">${esc(task.title)}</b>
              <small>${task.due ? new Date(task.due).toLocaleDateString('ru',{timeZone:'UTC',day:'numeric',month:'short'}) : 'Без срока'}</small>
            </span>`).join('') || `<span>${icon('task',14)}Нет открытых задач</span>`}
          </main>
        </div>
      </div>`;
    }
    function control([key, label, options, hint]) {
      const value = draft[key];
      if (key === 'bot-history') hint = state.agentJobs?.length ? 'Сохранено поручений · ' + state.agentJobs.length : 'Здесь появятся результаты первых поручений.';
      const input = `id="pref-${key}" data-pref="${key}" aria-label="${label}"`;
      let el = '';
      if (key === 'accent') {
        el = '<div class="pref-swatches">' + Object.entries(accents).map(([id,[name, dark]]) =>
          `<button data-choice="accent" data-value="${id}" style="--chip:${dark}" title="${name}" aria-label="${name}"
            aria-pressed="${value === id}">${icon('check')}</button>`).join('') + '</div>';
      } else if (key === 'theme' || key === 'density') {
        el = '<div class="pref-tabs">' + Object.entries(options).map(([id,name]) =>
          `<button data-choice="${key}" data-value="${id}" aria-pressed="${value === id}">
          ${key === 'theme' ? icon({dark:'moon', light:'sun', system:'panel'}[id]) : ''}${name}</button>`).join('') + '</div>';
      } else if (options === true) {
        el = `<input ${input} role="switch" type="checkbox" ${value ? 'checked' : ''}>`;
      } else if (options === 'text') {
        el = `<input ${input} type="text" maxlength="42" value="${esc(value)}" autocomplete="off">`;
      } else if (options === 'action') {
        el = `<button class="pref-action" data-do="${key}">${label}</button>`;
      } else if (options === 'kbd') {
        el = `<kbd>${hint}</kbd>`;
      } else if (options) {
        el = `<select ${input}>${Object.entries(options).map(([k,text]) =>
          `<option value="${k}" ${k === value ? 'selected' : ''}>${text}</option>`).join('')}</select>`;
      }
      return `<div class="pref-row" data-setting="${key}">
        <div>${options === 'action' ? '' : label}${hint && options !== 'kbd' ? '<small>' + hint + '</small>' : ''}</div>${el}
      </div>`;
    }
    function drawPage() {
      const [name,,fields] = pages[section];
      let head = '';
      if (section === 'appearance') head = preview();
      if (section === 'bot') head = `<div class="pref-agent">${NBAgent.mark()}<span>Работает в этом браузере</span></div>`;
      if (section === 'profile') head = `<div class="pref-person">${avatar(draft.name)}<strong>${esc(draft.name)}</strong><small>${state.demo ? 'Демо' : 'Локально'}</small></div>`;
      if (section === 'members') head = [draft.name, ...state.people.slice(1)].map((person,i) =>
        `<div class="pref-person">${avatar(person)}${esc(person)}<small>${i ? 'Участник' : 'Владелец' + (draft.role ? ' · ' + esc(draft.role) : '')}</small></div>`).join('');
      if (section === 'data') head = `<p>${state.notes.length} стр. · ${state.tasks.length} задач · ${Math.ceil(new Blob([JSON.stringify(state)]).size / 1024)} КБ в снимке</p>`;
      box.innerHTML = `<h1 tabindex="-1">${name}</h1>${head}${fields.map(control).join('')}`;
      find('.pref-main').scrollTop = 0;
    }
    function choose(button) {
      section = button.dataset.section;
      mobile(true);
      drawNav();
      drawPage();
      const target = button.dataset.field ? find(`[data-setting="${button.dataset.field}"]`) : null;
      (target?.querySelector('button,select,input') || find('h1')).focus();
      target?.scrollIntoView({block:'center'});
    }
    function changed() {
      apply(draft);
      footer.hidden = !dirty();
      footer.querySelector('span').textContent = 'Есть изменения';
      if (section === 'profile') find('.pref-person strong').textContent = draft.name;
    }
    function close() {
      if (dirty()) return confirm.showModal();
      dialog.close();
    }
    function save() {
      for (const key of ['name','workspace','project','role']) draft[key] = draft[key].trim();
      if (!draft.name || !draft.workspace || !draft.project || state.people.slice(1).includes(draft.name)) {
        footer.querySelector('span').textContent = 'Проверьте имя и названия. Имя должно быть уникальным.';
        return;
      }
      const {name, mode, workspace, project, ...prefs} = draft;
      if (name !== state.people[0]) NBTasks.renameAssignee(state.people[0], name);
      state.people[0] = name;
      Object.assign(state, {mode, name: workspace, project, prefs});
      dialog.close();
      NB.render();
      restoreFocus();
      NB.save(true);
    }
    function perform(key) {
      if (dirty()) {
        footer.querySelector('span').textContent = 'Сначала сохраните или отмените изменения';
        return;
      }
      if (key === 'login') {
        dialog.close();
        NBStudio.login();
      }
      if (key === 'bot-new' || key === 'bot-history') {
        dialog.close();
        restoreFocus();
        NB.openAgent({screen:key === 'bot-new' ? 'new' : 'history'});
      }
      if (key === 'recent') {
        state.recent = [];
        NB.render();
        const button = find('[data-do="recent"]');
        button.textContent = NB.save() ? 'История очищена' : 'Только в этой вкладке';
        button.disabled = true;
      }
      if (key === 'export') {
        NBBoard.data();
        const file = new Blob([JSON.stringify(state, null, 2)], {type:'application/json'});
        const a = document.createElement('a');
        a.href = URL.createObjectURL(file);
        a.download = 'Nervboard.json';
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 1000);
      }
    }
    nav.onclick = event => {
      const button = event.target.closest('button');
      if (button) choose(button);
    };
    query.oninput = drawNav;
    query.onkeydown = event => {
      if (event.key === 'Enter' && nav.querySelector('button')) choose(nav.querySelector('button'));
    };
    box.oninput = event => {
      const el = event.target;
      if (!el.dataset.pref) return;
      draft[el.dataset.pref] = el.type === 'checkbox' ? el.checked : el.value;
      changed();
    };
    box.onclick = event => {
      const button = event.target.closest('button');
      if (!button) return;
      const {choice, value, do: key} = button.dataset;
      if (key) perform(key);
      if (!choice) return;
      draft[choice] = value;
      for (const item of button.parentElement.children) item.setAttribute('aria-pressed', item === button);
      changed();
    };
    find('[data-apply]').onclick = save;
    find('[data-cancel]').onclick = () => {
      draft = { ...original };
      drawPage();
      changed();
    };
    find('.pref-close').onclick = close;
    find('.pref-back').onclick = () => {
      mobile(false);
      query.focus();
    };
    find('[data-continue]').onclick = () => confirm.close();
    find('[data-discard]').onclick = () => {
      confirm.close();
      dialog.close();
    };
    dialog.oncancel = event => {
      if (event.target !== dialog) return;
      event.preventDefault();
      if (narrow.matches && dialog.classList.contains('show-page')) find('.pref-back').click();
      else close();
    };
    function restoreFocus() {
      if (document.querySelector('dialog[open]')) return;
      const source = previous.dataset.action;
      const target = previous.isConnected && previous !== document.body ? previous : source && document.querySelector('[data-action="' + source + '"]');
      (target || document.getElementById('content')).focus({ preventScroll: true });
    }
    dialog.onclose = () => {
      apply(dialog.open ? draft : state.prefs);
      if (document.activeElement === document.body) restoreFocus();
    };
    drawNav();
    drawPage();
    dialog.showModal();
    query.focus();
  }
  window.NBSettings = { defaults, apply, open };
})();
