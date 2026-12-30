(() => {
  const paragraph = text => ({ kind: 'paragraph', text });
  const heading = text => ({ kind: 'heading', text });
  const check = (text, checked = false) => ({ kind: 'check', text, checked });
  const link = id => ({ kind: 'task', id });
  const textBlocks = [
    ['paragraph', 'Текст', 'Т'],
    ['heading', 'Заголовок', 'H₂'],
    ['bullet', 'Список', 'list'],
    ['number', 'Нумерованный список', '1.'],
    ['check', 'Чекбокс', 'check'],
    ['quote', 'Цитата', '“'],
    ['code', 'Код', '&lt;/&gt;'],
  ];
  const blocks = [
    ...textBlocks,
    ['divider', 'Разделитель', 'minus'],
    ['task', 'Связать задачу', 'task'],
    ['create', 'Создать задачу', 'plus'],
    ['board', 'Доска', 'board'],
    ['table', 'Таблица', 'table'],
    ['image', 'Изображение', 'image'],
    ['file', 'Файл', 'file'],
  ];
  const embedded = block => !textBlocks.some(([kind]) => kind === block.kind);

  function glyph(name) {
    if (name === 'table' || name === 'image') {
      const path = name === 'table' ? 'M2 8h16M2 13h16M8 3v14' : 'M2 14l5-5 4 4 3-3 4 4M14 7h.2';
      return `<svg aria-hidden="true" viewBox="0 0 20 20" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5">
        <rect x="2" y="3" width="16" height="14" rx="2"/><path d="${path}"/></svg>`;
    }
    return name.length <= 2 || name.startsWith('&') ? name : NB.icon(name);
  }

  window.NBNotes = () => [
    {
      id: 'plan', parent: null, title: 'План встречи', date: '2026-12-26', cover: 'spectrum',
      blocks: [
        paragraph('Выбираем обложку для <b>зимнего каталога</b> и согласуем дату печати.'),
        heading('Что обсудить'),
        { kind: 'bullet', text: 'Какой снимок поставить на обложку и первый разворот?' },
        { kind: 'bullet', text: 'Где провести пробный показ и кого пригласить?' },
        heading('До пятницы'),
        check('Собрать фотографии со съёмки', true),
        check('Сверить подписи с авторами'),
        check('Заказать цветопробу на матовой бумаге'),
        heading('Связанные задачи'),
        link('ЗАП-3'), link('ЗАП-4'), link('ЗАП-5'),
      ],
    },
    {
      id: 'decisions', parent: 'plan', title: 'Выбор макета', date: '2026-12-25',
      blocks: [
        paragraph('Оставляем на обложке один кадр. Название переносим на корешок.'),
        heading('Печать'),
        check('Получить образцы бумаги', true),
        check('Сравнить тени на отпечатке и на экране'),
        link('ЗАП-8'),
      ],
    },
    {
      id: 'team', parent: null, title: 'Интервью с командой', date: '2026-12-23',
      blocks: [
        paragraph('Для вступления к каталогу запишем короткий разговор с фотографами.'),
        heading('Вопросы'),
        { kind: 'bullet', text: 'Какой кадр в серии появился первым?' },
        { kind: 'bullet', text: 'От какого снимка было труднее всего отказаться?' },
        heading('Подготовка'), link('ЗАП-7'),
      ],
    },
    {
      id: 'release', parent: null, title: 'План выпуска', date: '2026-12-24', cover: 'prism',
      blocks: [
        paragraph('Сначала отправляем один разворот на пробную печать. После сверки цвета передаём весь каталог.'),
        heading('До печати'), link('ЗАП-3'), link('ЗАП-5'), link('ЗАП-6'),
        heading('После печати'), link('ЗАП-1'), link('ЗАП-2'),
      ],
    },
  ];

  NBNotes.reveal = index => {
    const row = document.querySelector('.doc-content')?.children[index];
    if (!row) return;
    row.querySelector('.doc-text, .doc-task, th, .doc-board button, .doc-image, .doc-file, hr')?.focus({preventScroll:true});
    row.scrollIntoView({block:'center'});
    row.classList.add('agent-origin');
    setTimeout(() => row.classList.remove('agent-origin'), 3000);
  };

  // Keep only the inline formatting supported by this prototype.
  function markup(node) {
    if (node.nodeType === Node.TEXT_NODE) return NB.esc(node.nodeValue);
    if (node.nodeName === 'BR') return '<br>';
    const text = Array.from(node.childNodes, markup).join('');
    const tag = node.nodeName.toLowerCase();
    if (tag === 'a') {
      const url = NBMedia.safeURL(node.getAttribute('href'));
      if (url) return `<a href="${NB.esc(url)}">${text}</a>`;
    }
    return ['b', 'i', 'u', 'strike'].includes(tag) ? `<${tag}>${text}</${tag}>` : text;
  }

  function prepareLinks(field) {
    for (const a of field.querySelectorAll('a')) {
      a.target = '_blank';
      a.rel = 'noopener noreferrer';
      a.title = 'Открыть по ⌘ или Ctrl + щелчок';
    }
  }

  function button(action, label, icon, text = '') {
    return `<button type="button" data-do="${action}" title="${label}" aria-label="${label}">${icon}${text}</button>`;
  }

  function taskLine(id) {
    const task = NB.state.tasks.find(t => t.id === id);
    if (!task) {
      const link = NB.storedLink('Tasks', t => t.id === id);
      if (!link) return `<span tabindex="0" class="doc-task missing">${NB.esc(id)} · Задача недоступна</span>`;
      return `<button class="doc-task stored" data-do="open" data-task-id="${NB.esc(id)}">
        ${NB.icon(link.view, 16)}
        <span class="doc-id">${NB.esc(id)}</span>
        <span class="doc-subject">${NB.esc(link.title)}</span>
        <span class="doc-location">${link.status}</span>
      </button>`;
    }
    const due = task.due && new Date(task.due + 'T12:00:00').toLocaleDateString('ru', { day: 'numeric', month: 'short' });
    return `<button class="doc-task" data-do="open" data-task-id="${NB.esc(task.id)}">
      ${NB.statusIcon(task.status)}
      <span class="doc-id">${NB.esc(task.id)}</span>
      <span class="doc-subject">${NB.esc(task.title)}</span>
      ${due ? `<time>${due}</time>` : ''}
      ${task.assignee ? NB.avatar(task.assignee) : ''}
    </button>`;
  }

  const spectrum = document.getElementById('optic').href;
  const covers = [
    ['spectrum', 'Спектр', spectrum],
    ['prism', 'Призма', document.getElementById('prism').href],
    ['silver', 'Монохром', spectrum],
    ['none', 'Без обложки'],
  ];
  function coverFor(note, signal) {
    const cover = document.createElement('div');
    cover.className = 'doc-cover';
    cover.innerHTML = `
      <img width="3200" height="720" alt="" fetchpriority="high" draggable="false">
      <details>
        <summary></summary>
        <div class="cover-choices">
          ${covers.map(([key, label, src]) => `
            <button data-cover="${key}">
              ${src ? `<img width="48" height="24" alt="" src="${src}" draggable="false">` : NB.icon('minus')}
              ${label}${NB.icon('check', 14)}
            </button>
          `).join('')}
        </div>
      </details>`;
    const image = cover.firstElementChild;
    const picker = cover.querySelector('details');
    const summary = picker.querySelector('summary');
    const buttons = picker.querySelectorAll('button');
    function sync() {
      const mode = note.cover || 'none';
      cover.dataset.mode = mode;
      const src = covers.find(([key]) => key === mode)?.[2];
      if (src) image.src = src;
      else image.removeAttribute('src');
      summary.textContent = mode === 'none' ? 'Добавить обложку' : 'Изменить обложку';
      buttons.forEach(b => b.setAttribute('aria-pressed', b.dataset.cover === mode));
    }
    function close() {
      picker.open = false;
      summary.focus({ preventScroll: true });
    }
    for (const button of buttons) {
      button.onclick = () => {
        if (cover.dataset.mode === button.dataset.cover) return close();
        note.cover = button.dataset.cover;
        sync();
        NB.save(true);
        close();
      };
    }
    picker.onkeydown = event => {
      if (event.key === 'Escape') close();
      if (['ArrowUp', 'ArrowDown'].includes(event.key)) {
        event.preventDefault();
        picker.open = true;
        const next = event.key === 'ArrowDown' ? 1 : -1;
        const current = [...buttons].indexOf(event.target);
        const start = current < 0 && next < 0 ? 0 : current;
        buttons[(start + next + buttons.length) % buttons.length].focus();
      }
    };
    const dismiss = event => {
      if (!picker.contains(event.target)) picker.open = false;
    };
    document.addEventListener('pointerdown', dismiss, { signal });
    document.addEventListener('focusin', dismiss, { signal });
    sync();
    return cover;
  }

  function attachment(block) {
    const { esc, icon } = NB;
    const file = NBMedia.file(block.file);
    const title = esc(file?.name || block.title || 'Обложка');
    if (block.kind === 'image') {
      const src = NBMedia.photo(block.file);
      return src ? `<button class="doc-image" data-do="image" title="Увеличить изображение">
        <img src="${src}" alt="${title}" draggable="false">${icon('expand')}</button>` : 'Изображение недоступно';
    }
    return file ? `<button class="doc-file" data-do="download" title="Скачать файл">
      ${icon('file',18)} <span>${title}</span><small>${Math.ceil(file.size / 1024)} КБ</small>${icon('arrow-down')}</button>` :
      'Файл недоступен';
  }

  function table(block) {
    const rows = block.cells.map((cells,r) => {
      const tag = r ? 'td' : 'th';
      return `<tr>${cells.map((cell,c) => `<${tag} contenteditable="plaintext-only" spellcheck="${NB.state.prefs.spellcheck}"
        aria-label="Строка ${r+1}, столбец ${c+1}">${NB.esc(cell)}</${tag}>`).join('')}</tr>`;
    });
    return `<div class="doc-table"><div><table style="min-width:${block.cells[0].length * 116}px"><tbody>${rows.join('')}</tbody></table></div>
      ${button('add-row','Добавить строку',NB.icon('plus',14),'Строка')}
      ${button('add-column','Добавить столбец',NB.icon('plus',14),'Столбец')}</div>`;
  }

  function boardLink(block) {
    const card = document.createElement('div');
    card.className = 'doc-board';
    const frame = NBBoard.data().items.find(t => t.id === block.frame);
    const label = frame?.text || (block.frame ? 'Фрейм удалён' : NB.state.project);
    card.innerHTML = `<button data-do="board">${NB.icon('board')}
      <span>${NB.esc(label)}</span>Открыть доску ${NB.icon('northeast')}</button>`;
    if (frame || !block.frame) {
      const preview = NBBoard.preview(block.frame);
      preview.inert = true;
      card.prepend(preview);
    }
    return card;
  }

  function row(block, index) {
    const el = document.createElement('div');
    el.className = 'doc-block doc-' + block.kind + '-block';
    el.dataset.index = index;
    el.innerHTML = `<div class="doc-handles">
      ${button('insert', 'Добавить блок ниже', NB.icon('plus'))}
      ${button('options', 'Действия с блоком', NB.icon('grip'))}
    </div>`;
    el.querySelector('[data-do="options"]').draggable = true;
    if (block.kind === 'board') el.append(boardLink(block));
    else if (block.kind === 'image' || block.kind === 'file') el.insertAdjacentHTML('beforeend',attachment(block));
    else if (block.kind === 'table') el.insertAdjacentHTML('beforeend',table(block));
    else if (block.kind === 'divider') el.insertAdjacentHTML('beforeend','<hr tabindex="0" aria-label="Разделитель">');
    else if (block.kind === 'task') el.insertAdjacentHTML('beforeend', taskLine(block.id));
    else {
      if (block.kind === 'check') {
        const toggle = document.createElement('input');
        toggle.type = 'checkbox';
        toggle.setAttribute('aria-label', 'Отметить пункт');
        toggle.checked = block.checked;
        el.append(toggle);
      }
      const text = document.createElement(block.kind === 'heading' ? 'h2' : 'div');
      const source = document.createElement('template');
      source.innerHTML = block.text || '';
      text.innerHTML = markup(source.content);
      prepareLinks(text);
      text.className = 'doc-text';
      text.contentEditable = 'true';
      text.spellcheck = block.kind !== 'code' && NB.state.prefs.spellcheck;
      text.setAttribute('aria-label', blocks.find(([key]) => key === block.kind)[1]);
      text.dataset.hint = block.kind === 'paragraph' ? '/ для команд, @ для задачи' : 'Введите текст';
      el.append(text);
    }
    return el;
  }

  function strikeThrough(text) {
    if (document.documentElement.dataset.motion !== 'on') return;
    // Copy only the inline formatting so the moving line follows the same wraps.
    const range = document.createRange();
    range.selectNodeContents(text);
    const line = document.createElement('div');
    line.className = 'doc-strike';
    line.inert = true;
    line.style.left = text.offsetLeft + 'px';
    line.append(range.cloneContents());
    text.after(line);
    Promise.allSettled(line.getAnimations().map(a => a.finished)).then(() => line.remove());
  }

  let lastSession;
  window.renderEditor = (root, note) => {
    lastSession?.abort();
    lastSession = new AbortController();
    const { signal } = lastSession;
    const { esc, icon, save } = NB;
    const items = note.blocks;
    function ensureTail() {
      if (!items.length || embedded(items.at(-1))) items.push(paragraph(''));
    }
    ensureTail();
    const article = document.createElement('article');
    article.className = 'doc';
    const { wide, spellcheck, cover } = NB.state.prefs;
    article.classList.toggle('wide',wide);
    const author = NB.state.people[0];
    const date = new Date(note.date + 'T12:00:00').toLocaleDateString('ru', { day: 'numeric', month: 'long', year: 'numeric' });
    article.innerHTML = `
      <nav class="doc-outline" aria-label="Содержание страницы"><div></div></nav>
      <h1 contenteditable="plaintext-only" spellcheck="${spellcheck}" aria-label="Название страницы" data-hint="Без названия">${esc(note.title)}</h1>
      <div class="doc-meta">
        <span>${NB.avatar(author)}${esc(author)}</span>
        <time>${icon('calendar', 15)}${date}</time>
      </div>
      <div class="doc-content"></div>
      <div class="doc-notice" role="status" hidden></div>
      <section class="doc-popup" hidden></section>`;
    if (cover) root.append(coverFor(note, signal));
    root.append(article);
    const title = article.querySelector('h1');
    const content = article.querySelector('.doc-content');
    const popup = article.querySelector('.doc-popup');
    const outline = article.querySelector('.doc-outline > div');
    const lineAt = i => content.children[i];
    const fieldAt = i => lineAt(i)?.querySelector('.doc-text, .doc-task, th, .doc-board button, .doc-image, .doc-file, hr')
      || lineAt(i)?.querySelector('[data-do=options]');
    let noticeTimer;
    function notice(message) {
      const element = article.querySelector('.doc-notice');
      element.textContent = message;
      element.hidden = false;
      clearTimeout(noticeTimer);
      noticeTimer = setTimeout(() => element.hidden = true,4000);
    }

    function hide() {
      popup.hidden = true;
      popup.replaceChildren();
    }

    function focusBlock(i, end = false) {
      const field = fieldAt(i);
      if (!field) return;
      field.focus();
      if (field.isContentEditable) {
        const range = document.createRange();
        range.selectNodeContents(field);
        range.collapse(!end);
        getSelection().removeAllRanges();
        getSelection().addRange(range);
      }
    }

    function markSection(current) {
      if (!outline.offsetWidth) return;
      const top = root.getBoundingClientRect().top + 64;
      const links = [...outline.children];
      const active = links.findLast(link => current == null ?
        lineAt(link.dataset.section).getBoundingClientRect().top <= top : link.dataset.section === String(current));
      for (const link of links) {
        if (link === active) link.setAttribute('aria-current','location');
        else link.removeAttribute('aria-current');
      }
    }

    function headings() {
      const entries = [...content.querySelectorAll('h2.doc-text')];
      outline.replaceChildren();
      if (entries.length < 2) return;
      for (const heading of entries) {
        const i = Number(heading.closest('.doc-block').dataset.index);
        const entry = document.createElement('button');
        entry.dataset.section = i;
        entry.textContent = heading.textContent.trim() || 'Без заголовка';
        entry.onclick = () => {
          focusBlock(i);
          heading.scrollIntoView({block:'start'});
          markSection(i);
        };
        outline.append(entry);
      }
      markSection();
    }

    function redraw(i, end = false) {
      hide();
      ensureTail();
      content.replaceChildren(...items.map(row));
      window.NBAgent?.marks();
      headings();
      save(true);
      focusBlock(Math.min(i, items.length - 1), end);
    }

    function move(from, to) {
      if (to < 0 || to >= items.length || from === to) return;
      items.splice(to, 0, items.splice(from, 1)[0]);
      redraw(to, true);
      lineAt(to).classList.add('moved');
    }

    function place(box, above = false) {
      popup.hidden = false;
      const { width, height } = popup.getBoundingClientRect();
      const left = above ? (box.left + box.right - width) / 2 : box.left;
      const up = above ? box.top > height + 14 : box.bottom + height + 14 > innerHeight && box.top > height + 14;
      popup.style.left = Math.max(8, Math.min(innerWidth - width - 8, left)) + 'px';
      popup.style.top = Math.max(8, Math.min(innerHeight - height - 8, up ? box.top - height - 8 : box.bottom + 6)) + 'px';
    }

    let menuScrollTop;
    function menu(box, options, back, search = '') {
      hide();
      menuScrollTop = root.scrollTop;
      popup.className = 'doc-popup doc-menu';
      popup.scrollTop = 0;
      if (search) popup.innerHTML = `<label>${icon('search')}<input type="text" aria-label="${search}"
        placeholder="${search}" spellcheck="false"></label>`;
      for (const [label, glyph, action] of options) {
        const entry = document.createElement('button');
        entry.type = 'button';
        entry.innerHTML = `<span aria-hidden="true">${glyph}</span>${esc(label)}`;
        entry.onclick = () => {
          hide();
          action();
        };
        popup.append(entry);
      }
      const filter = popup.querySelector('input');
      const entries = [...popup.querySelectorAll('button')];
      if (filter) {
        const empty = document.createElement('small');
        empty.textContent = 'Ничего не найдено';
        empty.hidden = true;
        popup.append(empty);
        filter.oninput = () => {
          const term = filter.value.trim().toLowerCase();
          entries.forEach((entry, i) => entry.hidden = !options[i][0].toLowerCase().includes(term));
          empty.hidden = entries.some(entry => !entry.hidden);
          popup.scrollTop = 0;
        };
      }
      popup.onkeydown = event => {
        const visible = entries.filter(entry => !entry.hidden);
        if (event.target === filter && event.key === 'Enter' && !event.isComposing) {
          event.preventDefault();
          visible[0]?.click();
        } else if (['ArrowDown', 'ArrowUp'].includes(event.key) && visible.length) {
          event.preventDefault();
          const n = event.target === filter && event.key === 'ArrowUp' ? 0 : visible.indexOf(event.target);
          visible[(n + (event.key === 'ArrowDown' ? 1 : -1) + visible.length) % visible.length].focus();
        } else if (event.key === 'Escape') {
          event.preventDefault();
          event.stopPropagation();
          hide();
          back();
        }
      };
      place(box);
      (filter || entries[0]).focus({ preventScroll: true });
    }

    function insertMenu(i, box, replace, tasks = false) {
      const at = replace ? i : i + 1;
      const back = () => focusBlock(i, true);
      const add = block => {
        items.splice(at, replace ? 1 : 0, block);
        redraw(at);
      };
      const createTask = () => {
        back();
        NB.newTask(id => items.splice(at, replace ? 1 : 0, link(id)));
      };
      function pickTask() {
        const choices = NB.state.tasks.map(task => [
          `${task.id}  ${task.title}`, NB.statusIcon(task.status), () => add(link(task.id)),
        ]);
        choices.push(['Создать задачу', icon('plus'), createTask]);
        menu(box, choices, back, 'Номер или название задачи');
      }
      if (tasks) return pickTask();
      menu(box, blocks.map(([kind, label, mark]) => [
        label, glyph(mark), () => {
          if (kind === 'create') return createTask();
          if (kind === 'task') return pickTask();
          if (kind === 'image' || kind === 'file') {
            back();
            NBMedia.choose(kind === 'image',file => {
              if (article.isConnected) add({ kind, file });
            },notice);
          } else if (kind === 'board') {
            const frames = NBBoard.data().items.filter(t => t.kind === 'frame');
            if (!frames.length) return add({ kind });
            menu(box, [
              ['Вся доска',icon('board'),() => add({ kind })],
              ...frames.map(frame => [frame.text,icon('expand'),() => add({ kind, frame:frame.id })])
            ],back);
          } else if (kind === 'table') add({ kind, cells: Array.from({length:3}, () => ['','','']) });
          else if (kind === 'divider') add({ kind });
          else add({ kind, text: '' });
        },
      ]), back, 'Найти блок');
    }

    function optionsMenu(i, trigger) {
      const options = [['Добавить блок ниже', icon('plus'), () => insertMenu(i, trigger.getBoundingClientRect(), false)]];
      const block = items[i];
      if (window.NBAgent && !embedded(block) && NB.plainText(block.text).trim()) {
        options.push(['Передать в NervBot', NBAgent.mark(), () => {
          trigger.focus({preventScroll:true});
          NBAgent.open({noteId:note.id, blockIndex:i, text:NB.plainText(block.text).trim()});
        }]);
      }
      if (block.kind !== 'divider' && (embedded(block) || NB.plainText(block.text).trim())) {
        options.push([block.kind === 'board' ? 'Открыть доску' : 'На доску',icon('board'),() => NBBoard.placeBlock(block,note)]);
      }
      if (!embedded(block)) {
        options.push(['Изменить тип блока',icon('pen'),() =>
          menu(trigger.getBoundingClientRect(),textBlocks.map(([kind,label,mark]) => [
            label,glyph(mark),() => {
              block.kind = kind;
              redraw(i,true);
            }
          ]),() => trigger.focus())]);
      }
      options.push(['Дублировать',icon('copy'),() => {
        const duplicate = structuredClone(block);
        delete duplicate.uid;
        items.splice(i + 1,0,duplicate);
        redraw(i + 1);
      }]);
      if (i > 0) options.push(['Переместить выше', icon('arrow-up'), () => move(i, i - 1)]);
      if (i < items.length - 1) options.push(['Переместить ниже', icon('arrow-down'), () => move(i, i + 1)]);
      options.push(['Удалить блок', icon('trash'), () => {
        items.splice(i, 1);
        redraw(i);
      }]);
      menu(trigger.getBoundingClientRect(), options, () => trigger.focus());
    }

    function editLink(field,range) {
      const parent = range.startContainer.parentElement;
      const anchor = parent.closest('a');
      popup.className = 'doc-popup doc-link';
      popup.innerHTML = `<form><input aria-label="Адрес ссылки" type="url" placeholder="https://" required>
        <button class="nb-primary" aria-label="Применить ссылку">${icon('check')}</button>
        ${anchor ? button('unlink','Удалить ссылку',icon('trash')) : ''}</form>`;
      const input = popup.querySelector('input');
      const apply = command => {
        hide();
        field.focus();
        const selection = getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        if (command) {
          document.execCommand(command,false,NBMedia.safeURL(input.value));
          prepareLinks(field);
          selection.collapseToEnd();
        }
      };
      input.value = anchor?.href || '';
      input.oninput = () => input.setCustomValidity('');
      input.form.onsubmit = event => {
        event.preventDefault();
        if (NBMedia.safeURL(input.value)) return apply('createLink');
        input.setCustomValidity('Введите адрес HTTP или HTTPS без логина и пароля.');
        input.reportValidity();
      };
      if (anchor) popup.querySelector('[data-do=unlink]').onclick = () => apply('unlink');
      popup.onkeydown = event => {
        if (event.key === 'Escape') {
          event.preventDefault();
          apply();
        }
      };
      place(range.getBoundingClientRect(),true);
      input.focus();
      input.select();
    }

    function selectionTools() {
      if (!article.isConnected || popup.contains(document.activeElement)) return;
      if (!popup.hidden && popup.classList.contains('doc-menu')) return;
      const selection = getSelection();
      if (selection.isCollapsed || !content.contains(selection.anchorNode) || !content.contains(selection.focusNode) ||
          !content.contains(document.activeElement)) return hide();
      const range = selection.getRangeAt(0).cloneRange();
      const fields = [...content.querySelectorAll('.doc-text')].filter(field => range.intersectsNode(field));
      const field = fields[0];
      if (!field) return hide();
      const inline = field.contains(range.startContainer) && field.contains(range.endContainer);
      const clip = fields.map(field => {
        const part = range.cloneRange();
        if (!field.contains(part.startContainer)) part.setStart(field, 0);
        if (!field.contains(part.endContainer)) part.setEnd(field, field.childNodes.length);
        return part.toString();
      }).join('\n').trim();
      if (!clip) return hide();
      const i = Number(field.closest('.doc-block').dataset.index);
      const end = Number(fields.at(-1).closest('.doc-block').dataset.index);
      function restore() {
        if (NB.state.view !== 'note' || NB.state.noteId !== note.id) return;
        if (!field.isConnected || !content.contains(range.startContainer)) return NBNotes.reveal(i);
        field.focus({preventScroll:true});
        selection.removeAllRanges();
        selection.addRange(range);
      }
      popup.className = 'doc-popup doc-format';
      popup.innerHTML = (inline ? button('bold', 'Жирный', '<b>B</b>') +
        button('italic', 'Курсив', '<i>I</i>') +
        button('underline', 'Подчёркнутый', '<u>U</u>') +
        button('strikeThrough', 'Зачёркнутый', '<s>S</s>') +
        button('link', 'Ссылка', icon('link')) : '') +
        button('create', 'Создать задачу', icon('task'), 'Задача') +
        (window.NBAgent ? button('agent', 'Передать выделение в NervBot', NBAgent.mark(), 'NervBot') : '');
      popup.onkeydown = event => {
        if (event.key === 'Escape') {
          event.stopPropagation();
          selection.collapseToEnd();
          hide();
          field.focus();
        }
      };
      for (const control of popup.children) {
        const command = control.dataset.do;
        if (!['create','link','agent'].includes(command)) control.setAttribute('aria-pressed', document.queryCommandState(command));
        control.onmousedown = event => event.preventDefault();
        control.onclick = () => {
          if (command === 'agent') {
            hide();
            NBAgent.open({noteId:note.id, blockIndex:i, text:clip, onClose:restore});
            return;
          }
          restore();
          if (command === 'link') return editLink(field,range);
          if (command === 'create') {
            selection.collapseToEnd();
            hide();
            NB.newTask(id => items.splice(end + 1, 0, link(id)), clip);
          } else {
            document.execCommand(command);
            selectionTools();
          }
        };
      }
      place(range.getBoundingClientRect(), true);
    }

    title.oninput = () => {
      note.title = title.textContent.trim();
      NB.updateTitle(note.id, note.title);
    };
    title.onkeydown = event => {
      if (event.key === 'Enter' && !event.isComposing && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        focusBlock(0);
      }
    };
    content.replaceChildren(...items.map(row));
    headings();
    content.onbeforeinput = event => {
      if (event.target.matches('.doc-text') && ['/', '@'].includes(event.data) && !event.target.textContent && !event.isComposing && event.cancelable) {
        event.preventDefault();
        insertMenu(Number(event.target.parentElement.dataset.index), event.target.getBoundingClientRect(), true, event.data === '@');
      }
    };
    content.oninput = event => {
      const field = event.target;
      const row = field.closest('.doc-block');
      const block = items[row.dataset.index];
      if (block.kind === 'check') row.querySelector('.doc-strike')?.remove();
      if (field.type === 'checkbox') {
        block.checked = field.checked;
        if (field.checked) strikeThrough(field.nextElementSibling);
      } else if (field.matches('td,th')) block.cells[field.parentElement.rowIndex][field.cellIndex] = field.innerText;
      else {
        if (!field.textContent && field.innerHTML === '<br>') field.replaceChildren();
        block.text = markup(field);
        if (block.kind === 'heading') headings();
      }
      window.NBAgent?.marks();
      save(true);
    };
    content.onpaste = event => {
      event.preventDefault();
      document.execCommand('insertText', false, event.clipboardData.getData('text/plain'));
    };
    content.onclick = event => {
      const anchor = event.target.closest('a');
      if (anchor && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        const url = NBMedia.safeURL(anchor.href);
        if (url) window.open(url,'_blank','noopener,noreferrer');
      }
      const trigger = event.target.closest('button');
      if (!trigger) return;
      const i = Number(trigger.closest('.doc-block').dataset.index);
      const block = items[i];
      if (trigger.dataset.do === 'board') NBBoard.show(block.frame);
      if (trigger.dataset.do === 'download') NBMedia.download(block.file);
      if (trigger.dataset.do === 'image') {
        const preview = document.createElement('dialog');
        preview.className = 'doc-zoom';
        preview.append(trigger.querySelector('img').cloneNode());
        preview.insertAdjacentHTML('beforeend',button('close','Закрыть',icon('close')));
        article.append(preview);
        preview.onclick = () => preview.close();
        preview.onclose = () => preview.remove();
        preview.showModal();
      }
      if (trigger.dataset.do === 'add-row') {
        block.cells.push(block.cells[0].map(() => ''));
        redraw(i);
        lineAt(i).querySelector('tr:last-child td').focus();
      }
      if (trigger.dataset.do === 'add-column') {
        block.cells.forEach(row => row.push(''));
        redraw(i);
        lineAt(i).querySelector('th:last-child').focus();
      }
      if (trigger.dataset.do === 'open') {
        trigger.focus({preventScroll:true});
        if (!NB.openStoredTask(block)) NB.openTask(block.id);
      }
      if (trigger.dataset.do === 'insert') insertMenu(i, trigger.getBoundingClientRect(), false);
      if (trigger.dataset.do === 'options') optionsMenu(i, trigger);
    };
    content.onkeydown = event => {
      if (event.isComposing) return;
      const field = event.target;
      const i = Number(field.closest('.doc-block').dataset.index);
      const block = items[i];
      const key = event.key;
      if (event.altKey && ['ArrowDown', 'ArrowUp'].includes(key)) {
        event.preventDefault();
        move(i, i + (key === 'ArrowUp' ? -1 : 1));
        return;
      }
      if (field.matches('td,th')) {
        if (key === 'Enter' && !event.shiftKey && !event.ctrlKey && !event.metaKey) {
          event.preventDefault();
          const next = field.parentElement.nextElementSibling?.cells[field.cellIndex];
          if (next) next.focus();
          else focusBlock(i+1);
        }
        return;
      }
      if (embedded(block) && ['ArrowDown', 'ArrowUp'].includes(key)) {
        event.preventDefault();
        focusBlock(i + (key === 'ArrowUp' ? -1 : 1), key === 'ArrowUp');
        return;
      }
      if (!field.isContentEditable || !getSelection().rangeCount) return;
      const range = getSelection().getRangeAt(0);
      if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.code === 'Space' && !popup.hidden) {
        event.preventDefault();
        popup.firstChild.focus();
        return;
      }
      if (!field.contains(range.startContainer) || !field.contains(range.endContainer)) {
        if (key === 'Escape') {
          getSelection().collapseToEnd();
          hide();
        }
        return;
      }
      const before = document.createRange();
      before.selectNodeContents(field);
      before.setEnd(range.startContainer, range.startOffset);
      const after = document.createRange();
      after.selectNodeContents(field);
      after.setStart(range.endContainer, range.endOffset);
      if (['/', '@'].includes(key) && !event.metaKey && !event.ctrlKey && !field.textContent) {
        event.preventDefault();
        insertMenu(i, field.getBoundingClientRect(), true, key === '@');
      } else if (key === 'Enter' && !event.shiftKey && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        if (!field.textContent && block.kind !== 'paragraph') {
          items[i] = paragraph('');
          redraw(i);
        } else {
          block.text = markup(before.cloneContents());
          const kind = block.kind === 'heading' ? 'paragraph' : block.kind;
          items.splice(i + 1, 0, { kind, text: markup(after.cloneContents()) });
          redraw(i + 1);
        }
      } else if (key === 'Backspace' && range.collapsed && !before.toString() && i > 0) {
        event.preventDefault();
        if (block.kind !== 'paragraph') {
          block.kind = 'paragraph';
          redraw(i);
        } else if (!block.text || !embedded(items[i - 1])) {
          if (block.text) items[i - 1].text += block.text;
          items.splice(i, 1);
          redraw(i - 1, true);
        } else focusBlock(i - 1);
      } else if (key === 'ArrowUp' && !before.toString() && !event.shiftKey && i > 0) {
        event.preventDefault();
        focusBlock(i - 1, true);
      } else if (key === 'ArrowDown' && !after.toString() && !event.shiftKey) {
        event.preventDefault();
        focusBlock(i + 1);
      } else if (key === 'Escape') {
        hide();
        getSelection().collapseToEnd();
      }
    };
    let dragged;
    content.ondragstart = event => {
      if (!event.target.matches('[draggable="true"]')) return;
      const line = event.target.closest('.doc-block');
      dragged = Number(line.dataset.index);
      event.dataTransfer.effectAllowed = 'move';
      event.dataTransfer.setData('text/plain', '');
      event.dataTransfer.setDragImage(line, 8, 8);
      requestAnimationFrame(() => {
        if (dragged != null) line.classList.add('moving');
      });
    };
    content.ondragover = event => {
      if (dragged == null) return;
      event.preventDefault();
      const target = event.target.closest('.doc-block');
      content.querySelector('[data-drop]')?.removeAttribute('data-drop');
      if (target && +target.dataset.index !== dragged) target.dataset.drop = +target.dataset.index < dragged ? 'up' : 'down';
    };
    content.ondrop = event => {
      event.preventDefault();
      const target = event.target.closest('.doc-block');
      if (target && dragged != null) move(dragged, Number(target.dataset.index));
      dragged = null;
    };
    content.ondragend = () => {
      dragged = null;
      content.querySelector('.moving')?.classList.remove('moving');
      content.querySelector('[data-drop]')?.removeAttribute('data-drop');
    };
    document.addEventListener('selectionchange', selectionTools, { signal });
    document.addEventListener('keydown', event => {
      if (event.key === 'Tab' || event.key.startsWith('Arrow')) article.classList.add('doc-keyboard');
    }, { signal });
    article.onpointerdown = () => article.classList.remove('doc-keyboard');
    const dismiss = event => {
      if (!popup.contains(event.target)) hide();
    };
    document.addEventListener('pointerdown', dismiss, { signal });
    document.addEventListener('focusin', dismiss, { signal });
    root.addEventListener('scroll', () => {
      markSection();
      if (!popup.hidden && popup.classList.contains('doc-menu') && root.scrollTop !== menuScrollTop) hide();
      else selectionTools();
    }, { signal });
    window.addEventListener('resize', hide, { signal });
    if (!note.title) title.focus();
  };
})();
