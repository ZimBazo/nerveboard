(() => {
  const paragraph = text => ({ kind: 'paragraph', text });
  const heading = text => ({ kind: 'heading', text });
  const check = (text, checked = false) => ({ kind: 'check', text, checked });
  const link = id => ({ kind: 'task', id });
  const blocks = [
    ['paragraph', 'Текст', 'Т'],
    ['heading', 'Заголовок', 'H₂'],
    ['bullet', 'Список', '•'],
    ['check', 'Чекбокс', '☑'],
    ['task', 'Связать задачу', 'task'],
    ['create', 'Создать задачу', 'plus'],
  ];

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

  // Keep only the inline formatting supported by this prototype.
  function markup(node) {
    if (node.nodeType === Node.TEXT_NODE) return NB.esc(node.nodeValue);
    if (node.nodeName === 'BR') return '<br>';
    const text = Array.from(node.childNodes, markup).join('');
    const tag = node.nodeName.toLowerCase();
    return ['b', 'i', 'u', 'strike'].includes(tag) ? `<${tag}>${text}</${tag}>` : text;
  }

  function button(action, label, icon, text = '') {
    return `<button type="button" data-do="${action}" title="${label}" aria-label="${label}">${icon}${text}</button>`;
  }

  function taskLine(task) {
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

  function row(block, index) {
    const el = document.createElement('div');
    el.className = 'doc-block doc-' + block.kind + '-block';
    el.dataset.index = index;
    el.innerHTML = `<div class="doc-handles">
      ${button('insert', 'Добавить блок ниже', NB.icon('plus'))}
      ${button('options', 'Действия с блоком', NB.icon('grip'))}
    </div>`;
    el.querySelector('[data-do="options"]').draggable = true;
    if (block.kind === 'task') {
      const task = NB.state.tasks.find(t => t.id === block.id);
      el.insertAdjacentHTML('beforeend', task ? taskLine(task) : '<span>Задача недоступна</span>');
    } else {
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
      text.className = 'doc-text';
      text.contentEditable = 'true';
      text.setAttribute('aria-label', blocks.find(([key]) => key === block.kind)[1]);
      text.dataset.hint = block.kind === 'paragraph' ? 'Введите текст или / для команд' : 'Введите текст';
      el.append(text);
    }
    return el;
  }

  let lastSession;
  window.renderEditor = (root, note) => {
    lastSession?.abort();
    lastSession = new AbortController();
    const { signal } = lastSession;
    const { esc, icon, save } = NB;
    const items = note.blocks;
    if (!items.length || items.at(-1).kind === 'task') items.push(paragraph(''));
    const article = document.createElement('article');
    article.className = 'doc';
    const author = NB.state.people[0];
    const date = new Date(note.date + 'T12:00:00').toLocaleDateString('ru', { day: 'numeric', month: 'long', year: 'numeric' });
    article.innerHTML = `
      <h1 contenteditable="plaintext-only" aria-label="Название страницы" data-hint="Без названия">${esc(note.title)}</h1>
      <div class="doc-meta">
        <span>${NB.avatar(author)}${esc(author)}</span>
        <time>${icon('calendar', 15)}${date}</time>
      </div>
      <div class="doc-content"></div>
      <section class="doc-popup" hidden></section>`;
    root.append(coverFor(note, signal), article);
    const title = article.querySelector('h1');
    const content = article.querySelector('.doc-content');
    const popup = article.querySelector('.doc-popup');
    const lineAt = i => content.children[i];
    const fieldAt = i => lineAt(i)?.querySelector('.doc-text, .doc-task');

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

    function redraw(i, end = false) {
      hide();
      if (!items.length || items.at(-1).kind === 'task') items.push(paragraph(''));
      content.replaceChildren(...items.map(row));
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
    function menu(box, options, back) {
      hide();
      menuScrollTop = root.scrollTop;
      popup.className = 'doc-popup doc-menu';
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
      popup.onkeydown = event => {
        const entries = [...popup.children];
        const n = entries.indexOf(event.target);
        if (['ArrowDown', 'ArrowUp'].includes(event.key)) {
          event.preventDefault();
          entries[(n + (event.key === 'ArrowDown' ? 1 : -1) + entries.length) % entries.length].focus();
        } else if (event.key === 'Escape') {
          event.stopPropagation();
          hide();
          back();
        }
      };
      place(box);
      popup.firstChild.focus({ preventScroll: true });
    }

    function insertMenu(i, box, replace) {
      const at = replace ? i : i + 1;
      const back = () => focusBlock(i, true);
      const add = block => {
        items.splice(at, replace ? 1 : 0, block);
        redraw(at);
      };
      menu(box, blocks.map(([kind, label, glyph]) => [
        label, glyph.length > 2 ? icon(glyph) : glyph, () => {
          if (kind === 'create') {
            back();
            NB.newTask(id => items.splice(at, replace ? 1 : 0, link(id)));
          } else if (kind === 'task') {
            const choices = NB.state.tasks.map(t => [
              `${t.id}  ${t.title}`, NB.statusIcon(t.status), () => add(link(t.id)),
            ]);
            choices.push(['Создать задачу', icon('plus'), () => {
              back();
              NB.newTask(id => items.splice(at, replace ? 1 : 0, link(id)));
            }]);
            menu(box, choices, back);
          } else {
            add({ kind, text: '' });
          }
        },
      ]), back);
    }

    function optionsMenu(i, trigger) {
      const options = [['Добавить блок ниже', icon('plus'), () => insertMenu(i, trigger.getBoundingClientRect(), false)]];
      if (i > 0) options.push(['Переместить выше', icon('arrow-up'), () => move(i, i - 1)]);
      if (i < items.length - 1) options.push(['Переместить ниже', icon('arrow-down'), () => move(i, i + 1)]);
      options.push(['Удалить блок', icon('trash'), () => {
        items.splice(i, 1);
        redraw(i);
      }]);
      menu(trigger.getBoundingClientRect(), options, () => trigger.focus());
    }

    function selectionTools() {
      if (!article.isConnected || popup.contains(document.activeElement)) return;
      if (!popup.hidden && popup.classList.contains('doc-menu')) return;
      const selection = getSelection();
      const field = document.activeElement;
      if (selection.isCollapsed || !field.matches('.doc-text') ||
          !content.contains(field) || !field.contains(selection.anchorNode) || !field.contains(selection.focusNode)) {
        hide();
        return;
      }
      const range = selection.getRangeAt(0).cloneRange();
      const i = Number(field.parentElement.dataset.index);
      popup.className = 'doc-popup doc-format';
      popup.innerHTML = button('bold', 'Жирный', '<b>B</b>') +
        button('italic', 'Курсив', '<i>I</i>') +
        button('underline', 'Подчёркнутый', '<u>U</u>') +
        button('strikeThrough', 'Зачёркнутый', '<s>S</s>') +
        button('create', 'Создать задачу', icon('task'), 'Задача');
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
        if (command !== 'create') control.setAttribute('aria-pressed', document.queryCommandState(command));
        control.onmousedown = event => event.preventDefault();
        control.onclick = () => {
          field.focus();
          selection.removeAllRanges();
          selection.addRange(range);
          if (command === 'create') {
            const text = selection.toString().trim();
            selection.collapseToEnd();
            hide();
            NB.newTask(id => items.splice(i + 1, 0, link(id)), text);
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
    content.onbeforeinput = event => {
      if (event.data === '/' && !event.target.textContent && !event.isComposing && event.cancelable) {
        event.preventDefault();
        insertMenu(Number(event.target.parentElement.dataset.index), event.target.getBoundingClientRect(), true);
      }
    };
    content.oninput = event => {
      const field = event.target;
      const block = items[field.parentElement.dataset.index];
      if (field.type === 'checkbox') block.checked = field.checked;
      else {
        if (!field.textContent && field.innerHTML === '<br>') field.replaceChildren();
        block.text = markup(field);
      }
      save(true);
    };
    content.onpaste = event => {
      event.preventDefault();
      document.execCommand('insertText', false, event.clipboardData.getData('text/plain'));
    };
    content.onclick = event => {
      const trigger = event.target.closest('button');
      if (!trigger) return;
      const i = Number(trigger.closest('.doc-block').dataset.index);
      if (trigger.dataset.do === 'open') NB.openTask(items[i].id);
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
      if (field.matches('.doc-task') && ['ArrowDown', 'ArrowUp'].includes(key)) {
        event.preventDefault();
        focusBlock(i + (key === 'ArrowUp' ? -1 : 1), key === 'ArrowUp');
        return;
      }
      if (!field.isContentEditable || !getSelection().rangeCount) return;
      const range = getSelection().getRangeAt(0);
      const before = document.createRange();
      before.selectNodeContents(field);
      before.setEnd(range.startContainer, range.startOffset);
      const after = document.createRange();
      after.selectNodeContents(field);
      after.setStart(range.endContainer, range.endOffset);
      if (key === '/' && !event.metaKey && !event.ctrlKey && !field.textContent) {
        event.preventDefault();
        insertMenu(i, field.getBoundingClientRect(), true);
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
        } else if (!block.text || items[i - 1].kind !== 'task') {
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
      } else if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.code === 'Space' && !popup.hidden) {
        event.preventDefault();
        popup.firstChild.focus();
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
      if (!popup.hidden && popup.classList.contains('doc-menu') && root.scrollTop !== menuScrollTop) hide();
      else selectionTools();
    }, { signal });
    window.addEventListener('resize', hide, { signal });
    if (!note.title) title.focus();
  };
})();
