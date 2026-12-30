(() => {
  const unread = () => NB.state.prefs.quiet ? 0 : NB.state.inbox.filter(item => !item.read).length;
  function notify(task, action) {
    const { prefs, inbox } = NB.state;
    if (!prefs.events) return;
    inbox.unshift({ id: task.id, action, read: false, date: Date.now() });
    NB.tree();
    if (!prefs.sound || prefs.quiet || !window.AudioContext) return;
    const audio = new AudioContext();
    const source = audio.createOscillator(), gain = audio.createGain();
    source.connect(gain).connect(audio.destination);
    source.frequency.value = 640;
    gain.gain.value = .05;
    gain.gain.exponentialRampToValueAtTime(.0001, audio.currentTime + .15);
    source.onended = () => audio.close();
    source.start();
    source.stop(audio.currentTime + .16);
  }
  function move(type, id, to, from = '') {
    const { state } = NB;
    const list = prefix => state[prefix ? prefix + type : type.toLowerCase()];
    const source = list(from), destination = list(to);
    const item = source.find(row => row.id === id);
    if (!item) return;
    const batch = [item];
    for (const entry of batch) {
      batch.push(...source.filter(row => row.parent === entry.id && !batch.includes(row)));
    }
    if (type === 'Tasks' && !to && !destination.some(row => row.id === item.parent)) item.parent = null;
    for (const entry of batch) {
      if (type === 'Tasks') {
        const action = !to ? 'Задача восстановлена' : to === 'archived' ? 'Перенесена в архив' : 'Перенесена в корзину';
        NBTasks.record(entry, action);
      }
      source.splice(source.indexOf(entry), 1);
      destination.push(entry);
    }
    state.recent = state.recent.filter(id => state.notes.some(note => note.id === id));
    if (type === 'Tasks' && (state.view === 'note' || state.view === 'inbox')) {
      NB.save(true);
      NB.render();
      return;
    }
    NB.go(state.view === 'note' ? 'home' : state.view, state.mine ? 'mine' : null, true);
  }
  function restoreButton({type, id}) {
    const button = document.querySelector(`.library-item [data-type="${type}"][data-id="${CSS.escape(id)}"][data-to=""]`);
    button?.scrollIntoView({block:'center'});
    return button;
  }
  function eventButton(entry) {
    const index = NB.state.inbox.indexOf(entry);
    return document.querySelector(`.library-item[data-event="${index}"]`);
  }
  function render(root) {
    const { state, esc, icon, statusIcon } = NB;
    const isInbox = state.view === 'inbox';
    const archive = state.view === 'archive';
    const prefix = archive ? 'archived' : 'trashed';
    const title = isInbox ? 'Входящие' : archive ? 'Архив' : 'Корзина';
    const parentPath = !isInbox && NB.pagePaths([...state.notes, ...state.archivedNotes, ...state.trashedNotes]);
    function item(entry, type) {
      const task = type === 'Tasks';
      const detail = task ? entry.id : parentPath(entry.parent);
      const label = `library-${type}-${entry.id}`;
      return `<div class="library-item">
        ${task ? statusIcon(entry.status) : icon('file')}
        <span id="${label}">${esc(NB.itemTitle(entry))}${detail ? `<small>${esc(detail)}</small>` : ''}</span>
        <button data-type="${type}" data-id="${entry.id}" data-to="" aria-describedby="${label}">Восстановить</button>
        ${archive ? `<button data-type="${type}" data-id="${entry.id}" data-to="trashed" aria-describedby="${label}">В корзину</button>` : ''}
      </div>`;
    }
    const rows = isInbox ? state.inbox.map((event, index) => {
      const task = state.tasks.find(t => t.id === event.id);
      const stored = !task && NB.storedLink('Tasks', t => t.id === event.id);
      const title = task ? NB.itemTitle(task) : stored?.title || 'Задача недоступна';
      return `<button class="library-item" data-event="${index}">
        ${event.read ? icon('check') : icon('bell')}
        <span><small>${esc(event.action)} · ${esc(event.id)}</small>${esc(title)}</span>
        ${task ? statusIcon(task.status) : ''}
        ${stored ? `<small class="event-location">${icon(stored.view, 14)}${stored.status}</small>` : ''}
      </button>`;
    }).join('') : ['Notes','Tasks'].map(type => state[prefix + type].map(row => item(row,type)).join('')).join('');
    root.innerHTML = `<article class="studio-library">
      <header><h1>${title}</h1>${isInbox && state.inbox.some(item => !item.read) ? '<button data-read>Прочитать всё</button>' : ''}</header>
      ${rows || '<p>' + (isInbox ? 'Новых событий пока нет.' : 'Здесь появятся страницы и задачи из меню документа или карточки.') + '</p>'}
    </article>`;
    const library = root.querySelector('article');
    library.onkeydown = event => {
      if (event.key === 'Enter' && event.repeat) event.preventDefault();
    };
    library.onclick = event => {
      const button = event.target.closest('button');
      if (!button) return;
      const {id, type, to, event: index} = button.dataset;
      if (id) {
        const top = root.scrollTop;
        const position = [...root.querySelectorAll('.library-item')].indexOf(button.closest('.library-item'));
        move(type, id, to, prefix);
        const remaining = root.querySelectorAll('.library-item');
        root.scrollTop = top;
        remaining[Math.min(position, remaining.length - 1)]?.querySelector('button').focus();
        return;
      }
      if (button.hasAttribute('data-read')) {
        state.inbox.forEach(row => row.read = true);
        NB.save();
        NB.render();
        root.querySelector('[data-event]')?.focus();
        return;
      }
      const entry = state.inbox[index];
      if (!entry) return;
      entry.read = true;
      if (NB.openStoredTask(entry)) return;
      NB.save();
      NB.render();
      eventButton(entry).focus({preventScroll:true});
      if (state.tasks.some(task => task.id === entry.id)) NB.openTask(entry.id);
    };
  }
  function login() {
    const { icon, esc, key, baseKey } = NB;
    const dialog = document.getElementById('welcome');
    const spaces = [];
    function switchTo(id, snapshot) {
      if (id === key) return dialog.close();
      if (!NB.save()) return failed();
      try {
        if (snapshot) localStorage.setItem(id, JSON.stringify(snapshot));
        localStorage.setItem(baseKey + '.active', id);
        location.reload();
      } catch {
        failed();
      }
    }
    function failed() {
      dialog.querySelector('[role=alert]').textContent = 'Не удалось сохранить пространство. Проверьте доступ к хранилищу браузера.';
    }
    function draw(create = false) {
      dialog.innerHTML = `<div class="welcome-art"><b>Nervboard</b></div>
        <form>
          <button type="button" data-dismiss aria-label="Закрыть">${icon('close', 18)}</button>
          <h1>${create ? 'Новое пространство' : 'Вход в студию'}</h1>
          <p>Локальное демо. Для знакомства достаточно вымышленного имени.</p>
          ${create ? `
            <label>Ваше имя<input name="user" required maxlength="42" autocomplete="off" placeholder="Саша"></label>
            <label>Пространство<input name="space" required maxlength="42" autocomplete="off" placeholder="Дизайн-бюро"></label>
            <label>Первый проект<input name="project" required maxlength="42" autocomplete="off" placeholder="Новый каталог"></label>
            <button class="nb-primary" type="submit">Создать и открыть ${icon('forward')}</button>
            <button type="button" data-back>Назад</button>` :
            spaces.map(({id,name,user},i) =>
              `<button type="button" data-space="${i}">${icon('home', 20)}<span>${esc(name)}<small>${esc(user)}</small></span>
                ${key === id ? icon('check') : icon('forward')}</button>`).join('') +
              `<button type="button" data-create class="nb-primary">${icon('plus')}Создать пространство</button>`}
          <div role="alert"></div>
        </form>`;
      const form = dialog.querySelector('form');
      form.onclick = event => {
        const el = event.target.closest('button');
        if (!el) return;
        if (el.hasAttribute('data-create')) draw(true);
        if (el.hasAttribute('data-back')) draw(false);
        if (el.dataset.space != null) switchTo(spaces[el.dataset.space].id);
      };
      form.onsubmit = event => {
        event.preventDefault();
        if (!create) return;
        const {space,project,user} = form.elements;
        if ([space,project,user].some(item => !item.value.trim())) {
          form.querySelector('[role=alert]').textContent = 'Заполните все три поля.';
          return;
        }
        switchTo(baseKey + '.space.' + crypto.randomUUID(),
          NB.fresh(space.value.trim(), project.value.trim(), user.value.trim(), false));
      };
      if (create) form.elements.user.focus();
    }
    try {
      const ids = [baseKey, ...Object.keys(localStorage).filter(id => id.startsWith(baseKey + '.space.'))];
      for (const id of ids) {
        const saved = id === key ? NB.state : JSON.parse(localStorage.getItem(id));
        if (saved) spaces.push({id,name:saved.name,user:saved.people[0]});
      }
    } catch {
      spaces.push({id:key,name:NB.state.name,user:NB.state.people[0]});
    }
    draw();
    dialog.showModal();
  }
  window.NBStudio = { unread, notify, move, restoreButton, eventButton, render, login };
})();
