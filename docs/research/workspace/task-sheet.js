(() => {
  const sheet = document.getElementById('task-sheet');
  let resize;
  sheet.addEventListener('close', () => {
    if (!sheet.open) resize?.disconnect();
  });
  const fields = {
    title:'Название', description:'Описание', status:'Статус', assignee:'Исполнитель',
    start:'Начало', due:'Срок', priority:'Приоритет', tags:'Метки', depends:'Зависит от'
  };

  function wouldCycle(task, candidate) {
    const { tasks, archivedTasks, trashedTasks } = NB.state;
    const all = [...tasks, ...archivedTasks, ...trashedTasks];
    const queue = [candidate.id], visited = new Set();
    for (const id of queue) {
      if (id === task.id || id === task.parent) return true;
      if (visited.has(id)) continue;
      visited.add(id);
      const node = all.find(t => t.id === id);
      queue.push(...(node?.depends || []), ...all.filter(t => t.parent === id).map(t => t.id));
    }
    return false;
  }

  function activity(entries, comments) {
    const { esc, avatar } = NB;
    const time = new Intl.DateTimeFormat('ru', { dateStyle:'medium', timeStyle:'short' });
    function value(key, text) {
      if (!text || !text.length) return 'Не задано';
      if (key === 'status') return NBTasks.labels[text];
      if (key === 'priority') return NBTasks.priorities[text];
      if (key === 'start' || key === 'due') return new Date(text).toLocaleDateString('ru', {timeZone:'UTC'});
      return esc(Array.isArray(text) ? text.join(', ') : text);
    }
    function change({key, before, after}) {
      return `<div><b>${fields[key]}</b> <del>${value(key, before)}</del>
        ${NB.icon('forward',12)} <span>${value(key, after)}</span></div>`;
    }
    return (entries || []).map(entry => `<div class="sheet-entry">
      ${avatar(entry.author)}
      <div><div class="sheet-author">${esc(entry.author)}${entry.source ? ' · ' + esc(entry.source) : ''}
        <time datetime="${new Date(entry.at).toISOString()}">${time.format(entry.at)}</time></div>
        ${comments ? `<p>${esc(entry.text)}</p>` : entry.changes ? entry.changes.map(change).join('') : esc(entry.action)}
      </div>
    </div>`).join('');
  }

  function locateCard(id) {
    const card = id && document.querySelector(`.task-kanban .task-row[data-task="${id}"]`);
    const rect = card && card.getBoundingClientRect();
    const visible = rect && rect.bottom > 0 && rect.top < innerHeight;
    sheet.classList.toggle('from-card', !!visible);
    if (!visible) return;
    sheet.style.setProperty('--card-x', rect.left + 'px');
    sheet.style.setProperty('--card-y', rect.top + 'px');
    sheet.style.setProperty('--card-w', rect.width + 'px');
    sheet.style.setProperty('--card-h', rect.height + 'px');
  }

  window.NBTaskSheet = function(task, {onCreate, focusAfterSave = true}) {
    const creating = !!onCreate;
    const { state, esc, action, icon } = NB;
    const { labels, priorities, statusIcon, options } = NBTasks;
    const fromDeadlines = document.activeElement.closest('.studio-tasks-block');
    const fromBlock = document.activeElement.closest('.doc-task-block')?.dataset.index;
    const fromEvent = state.inbox[document.activeElement.dataset.event];
    const assignees = Object.fromEntries(state.people.map(name => [name, name]));
    const originIndex = task.origin && window.NBAgent ? NBAgentRules.locate(task.origin) : -1;
    const origin = originIndex >= 0 && state.notes.find(note => note.id === task.origin.id);
    const sticker = task.origin?.stickerId && state.canvas?.items.find(item => item.id === task.origin.stickerId);
    const sources = state.notes.filter(n => n !== origin && n.blocks.some(block => block.kind === 'task' && block.id === task.id));
    const children = state.tasks.filter(t => t.parent === task.id);
    const parent = state.tasks.find(t => t.id === task.parent);
    const candidates = state.tasks.filter(t => t.id !== task.id);
    const following = candidates.filter(t => t.depends.includes(task.id));
    const unavailable = task.depends.filter(id => !candidates.some(t => t.id === id));
    const proposed = {};
    const pendingChildren = [];
    const childStatus = new Map(children.map(child => [child.id, child.status]));

    function linked(entry) {
      return `<button type="button" data-related="${esc(entry.id)}">${statusIcon(entry.status)}
        <small>${esc(entry.id)}</small><span>${esc(entry.title)}</span><small aria-hidden="true">${labels[entry.status]}</small></button>`;
    }
    function dateField(key) {
      return `<label>${fields[key]}<span class="sheet-date">
        <input type="date" name="${key}" value="${esc(task[key])}">
        <span aria-hidden="true"></span>
      </span></label>`;
    }
    function dependencies() {
      if (!candidates.length && !unavailable.length) return '';
      return `<details class="task-dependencies">
        <summary>${icon('link',15)}Зависит от <span></span>${icon('chevron-down',14)}</summary>
        ${candidates.map(t => {
          const cyclic = wouldCycle(task, t);
          return `<label><input type="checkbox" name="depends" value="${esc(t.id)}"
            ${task.depends.includes(t.id) ? 'checked' : ''} ${cyclic ? 'disabled' : ''}>
            <span>${esc(t.id)} · ${esc(t.title)}${cyclic ? ' (создаст цикл)' : ''}</span></label>`;
        }).join('')}
        ${unavailable.map(id => `<label><input type="checkbox" name="depends" value="${esc(id)}" checked>${esc(id)} · недоступна</label>`).join('')}
      </details>
      <div class="sheet-requires" aria-live="polite"></div>`;
    }
    function subtasks() {
      return `<div class="sheet-children">
        <h3>Подзадачи${children.length ? `<progress max="${children.length}" aria-label="Готово"></progress><span></span>` : ''}</h3>
        ${children.map(child => `<div><label><input type="checkbox" data-child="${esc(child.id)}"
          ${child.status === 'done' ? 'checked' : ''}></label>
          ${linked(child)}</div>`).join('')}
        <div class="sheet-pending" aria-live="polite"></div>
        <button type="button" data-subtask>${icon('plus',15)}Добавить подзадачу</button>
      </div>`;
    }
    function discussion() {
      return `<div class="sheet-activity">
        <div role="group" aria-label="Обсуждение и изменения">
          <button type="button" data-activity="comments" aria-pressed="true">Обсуждение${task.comments?.length ? ' · ' + task.comments.length : ''}</button>
          <button type="button" data-activity="history" aria-pressed="false">История</button>
        </div>
        <div data-feed="comments">
          <textarea aria-label="Комментарий" data-comment rows="1" placeholder="Добавить комментарий"></textarea>
          <small hidden>Комментарий добавится при сохранении задачи.</small>
          ${activity(task.comments, true)}
        </div>
        <div data-feed="history" hidden>${activity(task.history) || '<p>Здесь появятся сохранённые изменения.</p>'}</div>
      </div>`;
    }
    locateCard(!creating && task.id);
    sheet.classList.toggle('creating', creating);
    sheet.classList.remove('expanded');
    sheet.setAttribute('aria-label', creating ? 'Новая задача' : 'Карточка задачи ' + task.id);
    sheet.innerHTML = `
      <form>
        <header>
          <span id="task-mark">${statusIcon(task.status)}</span>
          <h2 tabindex="-1" ${creating ? '' : 'autofocus'}>${creating ? 'Новая задача' : esc(task.id)}</h2>
          ${creating ? '' : `
            <button type="button" data-links title="Связи задачи" aria-label="Связи задачи">${icon('link',16)}<span>Связи</span></button>
            ${window.NBAgent ? `<button type="button" data-task-agent>${NBAgent.mark()}NervBot</button>` : ''}
            ${action('expand','Развернуть карточку','type="button" data-expand aria-pressed="false"')}`}
          ${action('close', 'Закрыть карточку', 'type="button" data-dismiss')}
        </header>
        <section>
          <div class="sheet-text">
            <textarea name="title" aria-label="Название" rows="1" placeholder="Название задачи" required ${creating ? 'autofocus' : ''}>${esc(task.title)}</textarea>
            <textarea name="description" aria-label="Описание" placeholder="Добавить описание" rows="1">${esc(task.description)}</textarea>
          </div>
          <div class="task-fields">
            <label>Статус<select name="status">${options(labels, task.status)}</select></label>
            <label>Исполнитель<select name="assignee">${options({'': 'Не назначен', ...assignees}, task.assignee)}</select></label>
            ${dateField('start')}${dateField('due')}
            <label>Приоритет<select name="priority">${options(priorities,task.priority)}</select></label>
            <label>Метки<input name="tags" maxlength="128" placeholder="Через запятую" value="${esc(task.tags.join(', '))}"></label>
          </div>
          <div class="sheet-relations">
            ${parent ? `<h3>Родительская задача</h3>${linked(parent)}` : ''}
            ${dependencies()}
            ${following.length ? `<h3>От этой задачи зависят</h3>${following.map(linked).join('')}` : ''}
            ${origin ? `<h3>Из заметки</h3>
              <button type="button" data-source="${esc(origin.id)}" data-origin>${icon('file',15)}${esc(origin.title || 'Без названия')} · блок ${originIndex + 1}</button>` : ''}
            ${sticker ? `<h3>С доски</h3>
              <button type="button" data-source="${esc(sticker.id)}" data-origin>${icon('board',15)}Стикер · ${esc(sticker.text || 'Без текста')}</button>` : ''}
            ${sources.length ? `<h3>На страницах</h3>${sources.map(n =>
              `<button type="button" data-source="${esc(n.id)}">${icon('file',15)}${esc(n.title || 'Без названия')}</button>`
            ).join('')}` : ''}
          </div>
          ${creating ? '' : `<div class="sheet-work">${subtasks()}${discussion()}</div>`}
        </section>
        <footer>
          ${creating ? '' : action('archive', 'В архив', 'type="button" data-store="archived"') +
            action('trash', 'В корзину', 'type="button" data-store="trashed"')}
          <button type="button" data-dismiss>Отмена</button>
          <button type="submit" class="nb-primary">${creating ? 'Создать задачу' : 'Сохранить'}</button>
        </footer>
      </form>`;
    const form = sheet.querySelector('form');
    const { title, start, due, status } = form.elements;
    const comment = form.querySelector('[data-comment]');
    const summary = form.querySelector('.task-dependencies summary span');
    function fit(text) {
      if (!text.offsetWidth) return;
      text.style.height = 'auto';
      text.style.height = text.scrollHeight + 'px';
    }
    function fitAll() {
      form.querySelectorAll('textarea').forEach(fit);
    }
    function draft() {
      const data = new FormData(form);
      const values = Object.fromEntries(data);
      const selected = data.getAll('depends');
      values.depends = [...new Set([...task.depends.filter(id => selected.includes(id)), ...selected])];
      values.tags = [...new Set(values.tags.split(',').map(tag => tag.trim()).filter(Boolean))];
      values.title = values.title.trim();
      return values;
    }
    function drawLinks() {
      if (!summary) return;
      const selected = new FormData(form).getAll('depends');
      summary.textContent = selected.length ? String(selected.length) : 'Добавить';
      const list = candidates.filter(t => selected.includes(t.id));
      const waiting = list.filter(t => t.status !== 'done').map(t => t.id);
      const missing = selected.filter(id => unavailable.includes(id));
      form.querySelector('.sheet-requires').innerHTML = `
        ${waiting.length ? `<p data-blocked>${icon('lock',14)}Ждёт завершения ${esc(waiting.join(', '))}</p>` : ''}
        ${missing.length ? `<p>Недоступны в проекте · ${esc(missing.join(', '))}</p>` : ''}
        ${list.map(linked).join('')}`;
    }
    function drawProgress() {
      const pending = form.querySelector('.sheet-pending');
      if (pending) pending.innerHTML = pendingChildren.map((item,i) => `<div>
        <span>${esc(item.title)}<small>${labels[item.status]}${item.assignee ? ' · ' + esc(item.assignee) : ''}${item.due ? ' · ' + date(item.due) : ''} · Создастся при сохранении</small></span>
        ${action('close', 'Убрать подзадачу «' + item.title + '»', 'type="button" data-remove-child="' + i + '"')}
      </div>`).join('');
      const progress = form.querySelector('progress');
      if (!progress) return;
      for (const input of form.querySelectorAll('[data-child]')) {
        const id = input.dataset.child;
        input.setAttribute('aria-label', (input.checked ? 'Снять отметку о завершении ' : 'Завершить ') + id);
        const status = input.closest('label').nextElementSibling.lastElementChild;
        status.removeAttribute('aria-hidden');
        status.textContent = labels[childStatus.get(id)];
      }
      const done = children.filter(t => childStatus.get(t.id) === 'done').length;
      progress.value = done;
      progress.nextElementSibling.textContent = done + ' из ' + children.length;
    }
    const dateFormat = new Intl.DateTimeFormat('ru', { day:'numeric', month:'short', year:'numeric', timeZone:'UTC' });
    const date = value => dateFormat.format(new Date(value)).replace(/\s*г\.$/,'');
    const initial = JSON.stringify(draft());
    function refresh() {
      title.setCustomValidity(title.value.trim() ? '' : 'Укажите название задачи');
      due.min = start.value;
      for (const input of [start,due]) input.nextElementSibling.textContent = input.value ? date(input.value) : 'Без даты';
      form.querySelector('#task-mark').innerHTML = statusIcon(status.value);
      const dirty = pendingChildren.length || JSON.stringify(draft()) !== initial || !!comment?.value.trim() ||
        children.some(child => childStatus.get(child.id) !== child.status);
      form.querySelectorAll('[data-source],[data-subtask],[data-related],[data-store],[data-links]').forEach(button => {
        button.disabled = dirty;
        button.title = dirty ? 'Сначала сохраните изменения' : button.getAttribute('aria-label') || '';
      });
      if (comment) comment.nextElementSibling.hidden = !comment.value.trim();
    }
    form.oninput = ({target}) => {
      if (target.tagName === 'TEXTAREA') fit(target);
      if (target.name === 'depends') drawLinks();
      if (target.dataset.child) {
        const child = children.find(t => t.id === target.dataset.child);
        childStatus.set(child.id, target.checked ? 'done' : child.status === 'done' ? 'todo' : child.status);
        drawProgress();
      }
      refresh();
    };
    form.onclick = event => {
      const button = event.target.closest('button');
      if (!button || button.disabled) return;
      const { related, store, source, activity } = button.dataset;
      if (button.hasAttribute('data-links')) return NBFocus.show(task);
      if (button.hasAttribute('data-expand')) {
        const expanded = sheet.classList.toggle('expanded');
        button.setAttribute('aria-pressed', expanded);
        button.title = expanded ? 'Свернуть карточку' : 'Развернуть карточку';
        button.setAttribute('aria-label', button.title);
        button.innerHTML = icon(expanded ? 'panel' : 'expand');
        return fitAll();
      }
      if (activity) {
        for (const tab of form.querySelectorAll('[data-activity]')) tab.setAttribute('aria-pressed', tab === button);
        for (const feed of form.querySelectorAll('[data-feed]')) feed.hidden = feed.dataset.feed !== activity;
        return fitAll();
      }
      if (button.hasAttribute('data-remove-child')) {
        pendingChildren.splice(Number(button.dataset.removeChild), 1);
        drawProgress();
        refresh();
        form.querySelector('[data-remove-child], [data-subtask]').focus();
        return;
      }
      if (button.hasAttribute('data-task-agent')) {
        return NBAgent.open({ taskId:task.id, draft:{...task, ...draft(), pendingChildren:[...pendingChildren]}, onApply(changes) {
          if (!sheet.open || !sheet.contains(form)) return;
          for (const key of ['title','status','assignee','start','due']) {
            if (!Object.hasOwn(changes, key)) continue;
            form.elements[key].value = changes[key];
            proposed[key] = changes[key];
          }
          const normalize = text => text.trim().replace(/\s+/g,' ').toLowerCase();
          for (const child of changes.children || []) {
            if (!child.title.trim() || [...children, ...pendingChildren].some(item =>
              (child.request && child.request === item.request) || normalize(child.title) === normalize(item.title))) continue;
            pendingChildren.push(child);
          }
          drawProgress();
          refresh();
          fitAll();
          button.focus({preventScroll:true});
        }});
      }
      if (!store && !related && !source && !button.hasAttribute('data-subtask')) return;
      sheet.close('navigate');
      if (store) {
        NBStudio.move('Tasks', task.id, store);
        if (state.view === 'note' || state.view === 'inbox') restoreFocus();
        return;
      }
      if (button.hasAttribute('data-origin')) return NBAgent.source(task.origin);
      if (source) return NB.go('note', source);
      if (related) return NB.openTask(related);
      NB.newTask(null, '', state.prefs.status, { parent: task.id });
    };
    form.onkeydown = event => {
      if (event.key === 'Enter' && !event.isComposing &&
        (event.target === title || event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        form.requestSubmit();
      }
    };
    function restoreFocus() {
      if (fromEvent) {
        const button = NBStudio.eventButton(fromEvent);
        if (button) return button.focus();
      }
      const id = CSS.escape(task.id);
      const links = [...document.querySelectorAll(`#content :is([data-task-id="${id}"], [data-task="${id}"])`)]
        .filter(node => !node.closest('[inert], [hidden]'));
      const block = fromBlock && links.find(node => node.closest('.doc-task-block')?.dataset.index === fromBlock);
      const deadline = fromDeadlines && links.find(node => node.closest('.studio-tasks-block'));
      (block || deadline || links[0] || document.querySelector('.task-summary') || document.getElementById('content')).focus();
    }
    form.onsubmit = event => {
      event.preventDefault();
      const values = draft();
      let dirty = creating;
      if (creating) {
        Object.assign(task, values);
        state.tasks.push(task);
        state.nextTask++;
        NBTasks.recordCreation(task);
      } else dirty = NBTasks.update(task, values, proposed);
      for (const child of children) {
        if (NBTasks.update(child, {status:childStatus.get(child.id)}, task.id)) {
          NBTasks.record(task, child.id + ' · ' + labels[child.status]);
          NBStudio.notify(child, 'Статус изменён');
          dirty = true;
        }
      }
      for (const {title, status, assignee = '', due, request} of pendingChildren) {
        const child = {
          id:'ЗАП-' + state.nextTask++, parent:task.id, title:title.trim(), status, due, request,
          start:'', description:'', priority:'none', tags:[], depends:[], assignee
        };
        state.tasks.push(child);
        NBTasks.recordCreation(child, 'NervBot');
        NBStudio.notify(child, 'Подзадача создана');
        dirty = true;
      }
      if (comment?.value.trim()) {
        (task.comments ??= []).unshift({author:state.people[0], at:Date.now(), text:comment.value.trim()});
        NBTasks.record(task, 'Добавлен комментарий');
        dirty = true;
      }
      if (dirty) NBStudio.notify(task, creating ? 'Задача создана' : 'Задача изменена');
      sheet.close();
      onCreate?.(task.id);
      if (dirty) NB.save(true);
      NB.render();
      if (focusAfterSave) restoreFocus();
      locateCard(!creating && task.id);
    };
    drawLinks();
    drawProgress();
    refresh();
    sheet.showModal();
    sheet.scrollTop = 0;
    fitAll();
    resize?.disconnect();
    resize = new ResizeObserver(fitAll);
    resize.observe(sheet, { box:'border-box' });
  };
})();
