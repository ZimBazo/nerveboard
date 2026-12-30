window.NBAgent = (() => {
  const pane = document.getElementById('agent');
  const overlay = document.getElementById('agent-overlay');
  const entry = document.querySelector('.agent-entry');
  const narrow = matchMedia('(max-width: 1130px)');
  const rules = NBAgentRules;
  const escape = value => NB.esc(value);
  const q = selector => pane.querySelector(selector);
  const history = () => jobs.filter(job => !job.draft);
  const running = job => job.stage === 'read' || job.stage === 'check';
  const pending = job => job.result?.changes.some(p => !p.skip) && !job.decision;
  const stateNames = {read:'Читаю источники', check:'Проверяю задачи', stopped:'Остановлено', failed:'Нужна проверка', ready:'Готово'};
  const needsInput = result => result && !result.clarify && !result.changes.length && !result.lines.length;
  const status = job => job.decision || (pending(job) ? 'На проверку' :
    job.result?.clarify ? 'Нужно уточнить' : needsInput(job.result) ? 'Нет результата' : stateNames[job.stage]);
  const when = time => new Date(time).toLocaleString('ru', {day:'numeric',month:'short',hour:'2-digit',minute:'2-digit'});
  const mark = () => `<span class="agent-mark" aria-hidden="true">${NB.icon('list',17)}</span>`;
  const page = () => NB.state.view === 'note' ? 'note/' + NB.state.noteId : NB.state.view;
  const pageContext = () => NB.state.view === 'note' ?
    {project:false, notes:[NB.state.noteId], taskId:''} : {project:true, notes:[], taskId:''};
  const task = id => NB.state.tasks.find(t => t.id === id);
  const note = id => NB.state.notes.find(n => n.id === id);
  let jobs = [], current, context, card, opener, onClose, savedPanel, fromPage;
  let message = '', text = '', screen = 'result', editing = -1, committing = false;
  let viewingSource = false, resume, sourceFocus, guide;

  function init() {
    entry.insertAdjacentHTML('afterbegin', mark());
    jobs = structuredClone(NB.state.agentJobs || []);
    for (const job of jobs) if (running(job)) job.stage = 'stopped';
    try { text = sessionStorage.getItem(NB.key + '.prompt') || ''; } catch {}
    badge();
    narrow.addEventListener('change', () => {
      if (!pane.hidden) place();
      marks();
    });
    document.addEventListener('scroll',positionGuide,true);
    window.addEventListener('resize',positionGuide);
  }

  function prompt(value) {
    text = value;
    if (card) return;
    try {
      if (value) sessionStorage.setItem(NB.key + '.prompt', value);
      else sessionStorage.removeItem(NB.key + '.prompt');
    } catch {
      if (value) warn('Скопируйте поручение перед перезагрузкой. Браузер не сохранил текст.');
    }
  }

  function badge() {
    const waiting = history().filter(job => job.unread);
    const busy = history().some(running);
    entry.hidden = !pane.hidden && NB.state.prefs.botPosition === 'floating';
    entry.setAttribute('aria-expanded', !pane.hidden);
    entry.dataset.state = busy ? 'read' : waiting.length ? 'ready' : '';
    const label = busy ? 'Идёт обработка' : waiting.length ? 'Новых результатов · ' + waiting.length : '';
    entry.title = label ? 'NervBot · ' + label : 'NervBot';
    entry.setAttribute('aria-label', entry.title);
  }

  function warn(value) {
    message = value;
    const alert = q('.agent-message');
    if (alert) {
      alert.textContent = value;
      if (value) alert.scrollIntoView({block:'nearest'});
    }
  }

  function save() {
    warn(NB.saveProposal({agentJobs:structuredClone(history())}));
    badge();
    return !message;
  }

  function place() {
    const modal = Boolean(card) || narrow.matches;
    const focus = pane.contains(document.activeElement) && document.activeElement;
    if (modal && !overlay.open) {
      overlay.append(pane);
      overlay.showModal();
    } else if (!modal && overlay.open) {
      overlay.before(pane);
      overlay.close();
    }
    focus?.focus?.({preventScroll:true});
  }

  function pageChanged() {
    marks();
    if (!context || page() === fromPage || card || viewingSource) return;
    resume?.remove();
    sourceFocus = null;
    fromPage = page();
    if (pane.hidden) {
      current = context = null;
      return;
    }
    inspect(pageContext());
    draw();
  }

  function open(options = {}) {
    if (!pane.hidden && !Object.keys(options).length) return close();
    if (!pane.contains(document.activeElement)) opener = document.activeElement;
    onClose = options.onClose;
    message = '';
    fromPage = page();
    resume?.remove();
    if (options.draft) {
      savedPanel = {current, context, text, screen, editing, visible:!pane.hidden};
      card = options;
      text = '';
      inspect({project:false, notes:[], taskId:options.taskId});
    } else if (options.job) {
      select(options.job);
    } else if (options.screen) {
      inspect(pageContext());
      if (options.screen === 'history') screen = 'history';
    } else if (Object.keys(options).length) {
      const {noteId, text, blockIndex, stickerId, taskId} = options;
      const next = {project:false, taskId:taskId || '', notes:noteId && !text ? [noteId] : []};
      if (text) {
        const index = blockIndex ?? note(noteId)?.blocks.findIndex(b => NB.plainText(b.text || '').includes(text));
        next.clip = {id:noteId, index, stickerId, text};
      }
      inspect(next);
    } else {
      const waiting = history().find(job => job.unread && !running(job));
      if (waiting && !sourceFocus) select(waiting);
      else if (!current || current.preview && !sourceFocus && !current.edited) inspect(context || pageContext());
    }
    pane.hidden = false;
    draw();
    place();
    const focus = screen === 'history' ? 'h2' : sourceFocus ||
      (narrow.matches && options.screen !== 'new' ? 'h2' : '#agent-prompt');
    (q(focus) || q('h2')).focus({preventScroll:!sourceFocus});
    sourceFocus = null;
  }

  function close() {
    if (pane.hidden) return;
    pane.hidden = true;
    highlight();
    marks();
    if (overlay.open) {
      overlay.before(pane);
      overlay.close();
    }
    if (card) {
      jobs = history();
      card = null;
      ({current, context, text, screen, editing} = savedPanel);
      if (savedPanel.visible) {
        pane.hidden = false;
        draw();
      }
      savedPanel = null;
    }
    badge();
    const focus = opener !== document.body && opener?.offsetWidth ? opener :
      entry.offsetWidth ? entry : document.querySelector('#topbar [data-action=toggle]');
    focus?.focus({preventScroll:true});
    onClose?.();
    onClose = null;
  }

  function select(job) {
    current = job;
    context = structuredClone(job.context);
    screen = 'result';
    editing = -1;
    message = '';
    if (job.unread) {
      job.unread = false;
      save();
    }
  }

  function names(c) {
    const items = c.notes.map(id => {
      const title = note(id)?.title ?? 'Страница недоступна';
      const parts = c.excerpts?.filter(b => b.id === id).map(b => '§' + (b.index + 1));
      return (title || 'Без названия') + (parts?.length ? ' · ' + parts.join(', ') : '');
    });
    if (c.project) items.unshift(NB.state.project + ' · все задачи');
    if (c.taskIds?.length) items.unshift(c.taskIds.join(', '));
    if (c.taskId) items.unshift(c.taskId);
    if (c.clip) items.unshift(c.clip.stickerId ? 'Стикер на доске' : 'Выделение');
    return items;
  }

  function sources() {
    const {state} = NB;
    const item = (type,id,name,checked,key = '') => `<label>
      <input type="checkbox" data-kind="${type}" value="${escape(id)}" ${checked ? 'checked' : ''}>
      ${key ? `<span class="agent-key">${escape(key)}</span>` : ''}
      <span>${escape(name)}</span></label>`;
    const group = (type,id,name,rows,expanded,whole) => {
      const list = type === 'note' ? 'agent-parts-note-' + escape(id) : 'agent-parts-project';
      const unit = type === 'note' ? 'Блоки' : 'Задачи';
      return `<div class="agent-group" ${whole ? 'data-whole' : ''}>
        <div class="agent-group-title">
          ${item(type,id,name,false)}
          <button data-parts aria-expanded="${expanded}" aria-controls="${list}">
            ${unit} <span></span>${NB.icon('chevron-down',14)}</button>
        </div>
        <div class="agent-parts" id="${list}" ${expanded ? '' : 'hidden'}>${rows.join('')}</div>
      </div>`;
    };
    const tasks = state.tasks.map(t => item('task',t.id,t.title,
      context.project || context.taskId === t.id || context.taskIds?.includes(t.id),t.id));
    const pages = state.notes.map(n => {
      const title = n.title || 'Без названия';
      const selected = context.notes.includes(n.id);
      const parts = context.excerpts?.filter(b => b.id === n.id);
      const rows = rules.noteBlocks(n).map(b => item('block',b.index,b.text,
        selected && (!parts?.length || parts.some(p => p.index === b.index && p.text === b.text)), '§' + (b.index + 1)));
      return rows.length ? group('note',n.id,title,rows,selected,selected && !parts?.length) :
        `<small>${escape(title)} · нет текста</small>`;
    });
    return `<h2 tabindex="-1">Источники</h2>
      ${context.clip ? item('clip','',context.clip.text,true) : ''}
      ${tasks.length ? group('project','',state.project,tasks,!context.notes.length && !context.clip,context.project) :
        '<p>В проекте пока нет задач.</p>'}
      <h3>Страницы</h3>
      ${pages.join('') || '<p>В пространстве пока нет страниц.</p>'}`;
  }

  function syncGroup(group, changed) {
    const parent = group.querySelector('.agent-group-title input');
    const list = group.querySelector('.agent-parts');
    const children = list.querySelectorAll('input');
    // Явный список не должен расширяться, если позже в проекте или заметке появятся новые строки.
    if (changed) group.toggleAttribute('data-whole',changed === parent && parent.checked);
    if (changed === parent) for (const child of children) child.checked = parent.checked;
    const count = list.querySelectorAll(':checked').length;
    parent.checked = count === children.length;
    parent.indeterminate = count > 0 && !parent.checked;
    const toggle = group.querySelector('[data-parts]');
    toggle.querySelector('span').textContent = count + '/' + children.length;
    toggle.setAttribute('aria-label',toggle.textContent.trim() + ' · ' + parent.labels[0].textContent.trim());
  }

  function readSources() {
    const next = {project:!!q('[data-whole] [data-kind=project]'),taskId:'',notes:[]};
    if (!next.project) {
      const ids = [...pane.querySelectorAll('[data-kind=task]:checked')].map(e => e.value);
      if (ids.length === 1) next.taskId = ids[0];
      if (ids.length > 1) next.taskIds = ids;
    }
    if (q('[data-kind=clip]:checked')) next.clip = context.clip;
    for (const page of pane.querySelectorAll('[data-kind=note]')) {
      if (!page.checked && !page.indeterminate) continue;
      next.notes.push(page.value);
      const group = page.closest('.agent-group');
      if (group.hasAttribute('data-whole')) continue;
      for (const row of group.querySelectorAll('[data-kind=block]:checked')) {
        next.excerpts ??= [];
        next.excerpts.push({id:page.value,index:+row.value,text:row.labels[0].lastElementChild.textContent});
      }
    }
    return next;
  }

  function commands() {
    if (context.taskId) {
      const t = card?.draft || task(context.taskId);
      return ['Разбей на подзадачи',t?.status === 'done' ? 'Переведи в работу' : 'Переведи в Готово',
        'Перенеси срок на завтра',t?.assignee === NB.state.people[0] ? 'Сними исполнителя' : 'Назначь на меня'];
    }
    if (context.clip) return [context.clip.stickerId ? 'Создай задачу из стикера' : 'Создай задачу из выделения','Составь резюме'];
    if (context.notes.length) return ['Разбери встречу','Составь резюме','Выдели решения'];
    return [context.taskIds ? 'Составь сводку задач' : 'Составь сводку проекта',
      'Покажи блокировки','Проверь сроки','Покажи мои задачи в работе','Перенеси на пятницу'];
  }

  function composer() {
    const hint = context.taskId ? 'Перенеси срок на завтра' :
      context.clip || context.notes.length ? 'Выдели решения' : 'Покажи мои сроки';
    return `<form class="agent-compose">
      <div id="agent-commands" hidden>
        ${commands().map((label,i) => `<button type="button" data-example="${i}">${label}</button>`).join('')}
        <small>Поручения выполняются в этом браузере по встроенным правилам.</small>
      </div>
      <div class="agent-prompt-label"><label for="agent-prompt">${current.preview ? 'Поручение' : 'Уточнить поручение'}</label>
        <button type="button" data-commands aria-controls="agent-commands" aria-expanded="false">Команды <kbd>/</kbd></button></div>
      <div><textarea id="agent-prompt" required rows="1" maxlength="2000" placeholder="${hint}">${escape(text)}</textarea>
      <button type="submit" aria-label="Выполнить поручение" title="Выполнить поручение" ${text.trim()?'':'disabled'}>${NB.icon('arrow-up',18)}</button></div>
    </form>`;
  }

  function toggleCommands() {
    const menu = q('#agent-commands');
    menu.hidden = !menu.hidden;
    q('[data-commands]').setAttribute('aria-expanded',!menu.hidden);
    q(menu.hidden ? '#agent-prompt' : '[data-example]').focus();
  }

  function journal() {
    const entries = history();
    if (screen === 'clear') return `<h2 tabindex="-1">Очистить историю?</h2>
      <p>Поручения и непринятые предложения исчезнут. Задачи и заметки останутся.</p>
      <footer><button data-back>Отмена</button><button class="nb-primary" data-confirm-clear>Очистить историю</button></footer>`;
    return `<h2 tabindex="-1">История поручений</h2>
      ${entries.map(job => `<button class="agent-item" data-job="${escape(job.id)}">
        <span>${escape(job.prompt)}</span><small><time>${when(job.at)}</time>
          ${pending(job) ? `<strong>${escape(status(job))}</strong>` : escape(status(job))}</small>
      </button>`).join('') || '<p>Здесь появятся результаты ваших поручений.</p>'}
      ${entries.length ? '<button data-clear>Очистить историю</button>' : ''}`;
  }

  function quote(origin, index, kind) {
    if (!origin) return '';
    const name = origin.name || 'Без названия';
    return `<button class="agent-link" data-source="${index}" data-type="${kind}"
      title="${escape(origin.text)}"><span></span><span>${escape(name)}</span></button>`;
  }

  function editor(p) {
    const people = Object.fromEntries(NB.state.people.map(name => [name,name]));
    return `<form class="agent-editor">
      <label>Название<textarea data-field="title" required rows="2">${escape(p.title)}</textarea></label>
      <label>Исполнитель<select data-field="assignee">${NBTasks.options({'':'Не назначен',...people},p.assignee)}</select></label>
      <label>Статус<select data-field="status">${NBTasks.options(NBTasks.labels,p.status)}</select></label>
      <label>Срок<span class="sheet-date"><input data-field="due" type="date" value="${escape(p.due)}" min="${escape(p.before?.start)}">
        <span aria-hidden="true">${rules.dateLabel(p.due)}</span></span></label>
      <footer><button type="button" data-edit-cancel>Отмена</button>
      <button type="submit" data-edit-save>Готово ${NB.icon('check')}</button></footer>
    </form>`;
  }

  function difference(p) {
    const fields = {title:'Название', status:'Статус', due:'Срок', assignee:'Исполнитель'};
    const yearly = p.before.due?.slice(0,4) !== p.due?.slice(0,4);
    const date = value => value ? new Date(value+'T12:00:00').toLocaleDateString('ru',
      {day:'numeric',month:'short',year:yearly?'numeric':undefined}).replace(/ г\.$/,'') : 'Без срока';
    const format = (key, value) => key === 'status' ? NBTasks.labels[value] :
      key === 'due' ? date(value) : value || 'Не назначен';
    return Object.keys(fields).filter(key => p.before[key] !== p[key]).map(key =>
      `<div class="agent-diff"><small>${fields[key]}</small>
      <del>${escape(format(key,p.before[key]))}</del>
        <span>→</span><ins>${escape(format(key,p[key]))}</ins></div>`).join('') || '<small>Без изменений</small>';
  }

  function taskLink(id,style,content,attributes = '') {
    const active = task(id);
    const stored = !active && NB.storedLink('Tasks', item => item.id === id);
    if (!active && !stored) return `<div class="${style}">${content}<small>Задача недоступна</small></div>`;
    const suffix = stored ? `<span class="agent-location">${NB.icon(stored.view,14)}${stored.status}</span>` :
      style === 'agent-reference' ? NB.icon('northeast',13) : '';
    return `<button class="${style}" data-task-ref="${escape(id)}" ${attributes}>${content}${suffix}</button>`;
  }

  function taskLabel(label,id) {
    if (!id || card) return `<small>${escape(label)}</small>`;
    return taskLink(id,'agent-reference',escape(label),`title="Открыть задачу ${escape(id)}"`);
  }

  const taskLinks = id => [...pane.querySelectorAll(`[data-task-ref="${CSS.escape(id)}"]`)];

  function returnToResult({id,agent}) {
    const job = agent.unsaved?.preview ? agent.unsaved : jobs.find(item => item.id === agent.jobId);
    if (!job) return;
    open({job});
    q('section').scrollTop = agent.scrollTop;
    const link = taskLinks(id)[agent.index];
    link?.focus({preventScroll:true});
    link?.scrollIntoView({block:'nearest'});
  }

  function proposal(p,index,locked) {
    const enabled = !p.skip && !locked;
    const pick = enabled && !p.before;
    const title = `<strong class="${context.clip ? 'agent-detail' : ''}">${escape(p.title)}</strong>`;
    const fields = [p.parent, NBTasks.labels[p.status],p.assignee,p.due && rules.dateLabel(p.due)].filter(Boolean);
    const summary = p.outcome || p.skip || (locked ? 'Не принято' : p.edited ? fields.join(' · ') : '');
    return `<article class="agent-change${p.before?' agent-single':''}" data-index="${index}">
      ${pick ? `<label class="agent-select"><input id="agent-pick-${index}" type="checkbox" data-field="selected"
        aria-label="Выбрать · ${escape(p.title)}" ${p.selected?'checked':''}></label>` : ''}
      <div>
        ${p.before && !p.applied ? `<small class="agent-key">${escape(p.id)}</small>` : ''}
        ${p.applied ? taskLabel(p.applied,p.applied) : ''}
        ${pick && p.source && !context.clip ? `<label class="agent-title" for="agent-pick-${index}">${title}</label>` : title}
        ${summary ? taskLabel(summary,p.existingId) : ''}
        ${quote(p.source,index,'changes')}
      </div>
      ${enabled ? NB.action('pen','Изменить · ' + p.title,`data-edit="${index}" aria-expanded="${editing===index}"`) : ''}
      ${editing===index ? editor(p) : p.before && (enabled || p.applied) ? difference(p) : ''}
    </article>`;
  }

  function selection(result) {
    const choices = result.changes.filter(p => !p.skip);
    const count = choices.filter(p => p.selected).length;
    return { count, total:choices.length, summary:`${count} из ${choices.length}`,
      action:count === choices.length ? 'Снять выбор' : 'Выбрать все' };
  }

  function taskHeading(result,allowed,picked) {
    const first = result.changes[0];
    if (first.parent) return `<h3>${escape(result.summary)}</h3>`;
    if (!first.source || context.clip) return '';
    if (!allowed) return '<h3>Задачи</h3>';
    if (picked.total < 2) return '<h3>Выберите задачу</h3>';
    return `<div class="agent-selection">
      <h3>Задачи</h3><output data-selection-count aria-label="Выбрано задач">${picked.summary}</output>
      <button type="button" data-select-all>${picked.action}</button>
    </div>`;
  }

  function setSelection(inputs,checked) {
    const {result} = current;
    for (const input of inputs) {
      input.checked = checked;
      result.changes[input.closest('[data-index]').dataset.index].selected = checked;
    }
    current.edited = true;
    const picked = selection(result);
    if (q('[data-select-all]')) {
      q('[data-selection-count]').textContent = picked.summary;
      q('[data-select-all]').textContent = picked.action;
    }
    const apply = q('[data-apply]');
    if (apply) {
      apply.disabled = !picked.count;
      apply.textContent = applyLabel(result,picked.count);
    }
    if (!current.preview && !card) save();
  }

  function applyLabel(result,count) {
    if (card) return 'В черновик' + (count > 1 ? ' · ' + count : '');
    const first = result.changes[0];
    if (first.id) {
      const actions = {title:'Переименовать',status:'Сменить статус',due:first.due ? 'Перенести срок' : 'Снять срок',
        assignee:first.assignee ? 'Назначить' : 'Снять исполнителя'};
      const changed = Object.keys(actions).filter(key => first[key] !== first.before[key]);
      return changed.length === 1 ? actions[changed[0]] : 'Применить';
    }
    if (!count) return 'Создать задачи';
    const noun = count % 10 === 1 && count % 100 !== 11 ? 'задачу' :
      count % 10 >= 2 && count % 10 <= 4 && !(count % 100 >= 12 && count % 100 <= 14) ? 'задачи' : 'задач';
    return 'Создать ' + count + ' ' + noun;
  }

  function notes(result) {
    const sections = {'Решение':'Решения','Открытый вопрос':'Открытые вопросы','Поручение':'Поручения','Главное':'Главное'};
    return Object.entries(sections).map(([label, heading]) => {
      const items = result.lines.map((line,i) => line.label === label ?
        `<div class="agent-line">${escape(line.text)}${quote(line.source,i,'lines')}</div>` : '').join('');
      return items ? `<h3>${heading}</h3>${items}` : '';
    }).join('');
  }

  function reference(t,detail) {
    const content = `<span class="agent-key">${escape(t.id)}</span>
      <span><strong class="agent-detail">${escape(t.title)}</strong><small>${escape(detail)}</small></span>`;
    return card ? `<div class="agent-ref">${content}</div>` :
      taskLink(t.id,'agent-ref',content,`data-state="${escape(t.status)}"`);
  }

  function project() {
    const {tasks} = NB.state;
    const date = due => due ? new Date(due + 'T12:00:00').toLocaleDateString('ru',{day:'numeric',month:'long'}) : '';
    const detail = t => [NBTasks.labels[t.status],t.assignee,date(t.due)].filter(Boolean).join(' · ');
    const open = tasks.filter(t => t.status !== 'done').sort((a,b) => (a.due || 'z').localeCompare(b.due || 'z'));
    const blocked = open.find(t => t.depends.some(id => open.some(other => other.id === id)));
    const next = blocked ? open.filter(t => blocked.depends.includes(t.id)) : [];
    const upcoming = open.filter(t => t.due && t !== blocked && !next.includes(t)).slice(0,2);
    const links = blocked?.depends.map(task).filter(t => t?.status === 'done') || [];
    return `<h2 tabindex="-1">${blocked ? escape(blocked.id) + ' ждёт ' + next.map(t=>escape(t.id)).join(', ') : 'Ближайшие задачи'}</h2>
      ${blocked ? `<div class="agent-branch">${reference(blocked, detail(blocked))}
        <div>${next.map(t => reference(t,detail(t))).join('')}
          ${links.map(t => reference(t,detail(t))).join('')}</div>
      </div>` : ''}
      ${blocked && upcoming.length ? '<h3>Следующие сроки</h3>' : ''}
      ${(blocked ? upcoming : open.slice(0,5)).map(t => reference(t,detail(t))).join('')}
      ${!open.length ? `<p>В проекте нет открытых задач.</p>
        <button data-create>${NB.icon('plus')}Создать задачу</button>` : ''}`;
  }

  function taskDetail(t) {
    return [NBTasks.labels[t.status],t.assignee,rules.dateLabel(t.due)].filter(Boolean).join(' · ');
  }

  function taskPreview(t) {
    if (!t) return '<h2 tabindex="-1">Задача недоступна</h2>';
    return `<h2 tabindex="-1" class="agent-detail">${escape(t.title)}</h2>
      <small>${escape(taskDetail(t))}</small>
      ${t.description ? `<p class="agent-description">${escape(t.description)}</p>` : ''}
      <button data-split>${NB.icon('list')}Разбить на подзадачи</button>
      ${card ? '<small>Изменения останутся в черновике до сохранения карточки.</small>' : ''}`;
  }

  function report(result) {
    return result.lines.filter(line => line.id).map(line =>
      `<div class="agent-line">${reference({id:line.id,title:line.text},line.label)}
        ${line.links?.map(link => card ? `<small>${escape(link.label)}</small>` :
          taskLink(link.id,'agent-dependency',escape(link.label))).join('') || ''}
        ${line.reason && !card ? `<p>${escape(line.reason)}</p>` : ''}</div>`).join('');
  }

  const answers = new WeakMap();
  function deadline(value) {
    if (!value) return 'Выберите дату';
    return new Date(value + 'T12:00:00').toLocaleDateString('ru',
      {weekday:'long', day:'numeric', month:'long', year:'numeric'});
  }

  function clarification(job) {
    const {ids, field, value, known} = job.result.clarify;
    const answer = answers.get(job) || {id:ids.length === 1 ? ids[0] : '', value, clear:field === 'due' && value === ''};
    answers.set(job,answer);
    const choices = ids.map(id => card ? card.draft : task(id)).filter(Boolean);
    if (!choices.length) return '<p>Задачи недоступны. Проверьте источники.</p>';
    const name = t => escape(t.id + ' · ' + t.title);
    const target = ids.length === 1 ? `<strong>${name(choices[0])}</strong>` :
      `<label class="agent-task">Задача
        <select name="task" required><option value="">Выберите задачу</option>
        ${choices.map(t => `<option value="${escape(t.id)}" ${t.id===answer.id?'selected':''}>${name(t)}</option>`).join('')}
        </select></label>`;
    let control;
    if (field === 'due') {
      const {clear} = answer;
      control = `<label class="agent-task">Новый срок
        <span class="sheet-date">
          <input type="date" name="due" required value="${escape(answer.value || '')}" ${clear?'disabled':''}>
          <span aria-hidden="true"><span data-deadline>${deadline(answer.value)}</span>${NB.icon('calendar',16)}</span>
        </span></label>
        <label><input type="checkbox" name="clear" ${clear?'checked':''}>Снять срок</label>`;
    } else {
      const assign = field === 'assignee';
      const options = assign ? Object.fromEntries(NB.state.people.map(name => [name,name])) : NBTasks.labels;
      control = `<label class="agent-task">${assign?'Исполнитель':'Статус'}
        <select name="choice" required><option value="">${assign?'Выберите участника':'Выберите статус'}</option>
          ${NBTasks.options(options,answer.value)}
          ${assign ? `<option value="" data-clear-person ${answer.value===''?'selected':''}>Снять исполнителя</option>` : ''}
        </select></label>`;
    }
    return `<form class="agent-clarify" aria-labelledby="agent-question">
      <h3 id="agent-question">${escape(job.result.summary)}</h3>
      ${target}
      ${known?.status ? `<small>Новый статус · ${escape(NBTasks.labels[known.status])}</small>` : ''}
      ${control}
      <footer><button type="button" data-reword>Изменить текст</button>
        <button class="nb-primary" type="submit">Проверить</button></footer>
    </form>`;
  }

  function readAnswer(form) {
    const {task, due, clear, choice} = form.elements;
    const answer = answers.get(current);
    if (task) answer.id = task.value;
    if (due) {
      answer.clear = clear.checked;
      due.disabled = answer.clear;
      answer.value = due.value || null;
      form.querySelector('[data-deadline]').textContent = deadline(answer.value);
    } else answer.value = choice.selectedIndex > 0 ? choice.value : null;
    return answer;
  }

  async function reviewAnswer(form) {
    if (committing) return;
    const job = current;
    const {id,value,clear} = readAnswer(form);
    const contents = rules.collect(job.context,card?.draft);
    const result = rules.resolve(job.result.clarify,contents,id,clear ? '' : value);
    if (!result.changes.length) return warn(result.summary);
    committing = true;
    form.inert = true;
    try {
      const snapshot = await rules.snapshot(contents,result.changes);
      if (job !== current || pane.hidden || !form.isConnected) return;
      const next = {...job, result:prepare(result), snapshot};
      if (!card) {
        const failure = NB.saveProposal({agentJobs:structuredClone(history().map(item => item === job ? next : item))});
        if (failure) return warn(failure);
      }
      Object.assign(job,next);
      answers.delete(job);
      message = '';
      draw('h2');
    } finally {
      form.inert = false;
      committing = false;
    }
  }

  function results(job) {
    const {result} = job;
    const caption = names(context).join(' + ') || 'Выбрать источники';
    const child = NB.state.notes.find(n => context.notes.includes(n.parent) && !context.notes.includes(n.id));
    const source = card ? `<small>Черновик · ${escape(card.taskId)}</small>` :
      `<div class="agent-context"><button data-sources title="Изменить источники">
        ${NB.icon(context.taskId || context.taskIds ? 'task' : context.project ? 'folder' : 'file',15)}
        <span>${escape(caption)}</span>${NB.icon('chevron-down',13)}</button>
        ${child ? `<button data-include="${escape(child.id)}" title="Добавить страницу">${NB.icon('plus',14)} ${escape(child.title || 'Без названия')}</button>` : ''}
      </div>`;
    if (job.preview && !context.notes.length && !context.clip && !job.error) {
      if (context.taskId) return source + taskPreview(card?.draft || task(context.taskId));
      if (context.project) return source + project();
      if (context.taskIds) return source + '<h2 tabindex="-1">Выбранные задачи</h2>' +
        context.taskIds.map(task).filter(Boolean).map(t => reference(t,taskDetail(t))).join('');
    }
    const single = result?.changes[0]?.before || result?.clarify;
    const title = !job.preview ? escape(job.prompt) : context.clip ? 'Задача из фрагмента' :
      context.notes.length ? 'Разбор встречи' : 'Выбранные задачи';
    const picked = result && selection(result);
    const allowed = pending(job);
    return `${source}<h2 tabindex="-1" class="${single?'agent-request':''}">${title}</h2>
      ${!job.preview ? `<p class="agent-status" role="status">${escape(status(job))} · ${when(job.at)}</p>` : ''}
      ${running(job) ? '<button data-stop>Остановить</button>' : ''}
      ${job.error ? `<p>${escape(job.error)}</p>` : ''}
      ${result?.clarify ? clarification(job) : result ? `${result.changes.length ? `
        ${taskHeading(result,allowed,picked)}
        ${result.changes.map((p,i) => proposal(p,i,job.decision)).join('')}
        ${allowed && editing<0 ? `<footer class="agent-decision"><button data-reject>Отклонить</button>
          <button class="nb-primary" data-apply ${picked.count ? '' : 'disabled'}>${applyLabel(result,picked.count)}</button></footer>` : ''}` :
        !result.lines.length || result.lines[0].id && !job.preview ? `<p>${escape(result.summary)}</p>` : ''}
        ${notes(result)}${report(result)}` : ''}
      ${!job.preview && !running(job) && !result?.clarify ? `<button data-repeat>${NB.icon('recent')}Повторить</button>` : ''}`;
  }

  function draw(focus, keepScroll = false) {
    badge();
    if (pane.hidden) return;
    const y = keepScroll ? q('section')?.scrollTop : 0;
    pane.dataset.stage = current.stage;
    pane.innerHTML = `<header>
      ${screen !== 'result' ? NB.action('back','Назад','data-back',18) : ''}
      <strong>NervBot</strong>
      ${screen === 'result' && !card ? NB.action('recent','История поручений','data-history',18) : ''}
      ${!current.preview || screen === 'history' ? NB.action('plus','Новое поручение','data-new',18) : ''}
      ${NB.action('close','Закрыть NervBot','data-agent-close',18)}
      </header>
      <section><div class="agent-message" role="alert">${escape(message)}</div>
      ${screen === 'result' && current.preview && !card ? `<button data-refresh hidden>Обновить разбор</button>` : ''}
      ${screen === 'sources' ? sources() : screen === 'result' ? results(current) : journal()}</section>
      ${screen === 'sources' ? `<footer class="agent-sources-footer">
        <button data-back>Отмена</button><button class="nb-primary" data-done>Выбрать</button></footer>` :
        screen === 'result' && editing < 0 ? composer() : ''}`;
    for (const group of pane.querySelectorAll('.agent-group')) syncGroup(group);
    q('section').scrollTop = y || 0;
    marks();
    if (focus) (q(focus) || q('h2'))?.focus();
    q('.agent-editor')?.scrollIntoView({block:'nearest'});
  }

  function prepare(result) {
    const known = [...NB.state.tasks,...NB.state.archivedTasks,...NB.state.trashedTasks];
    if (card) for (const child of card.draft.pendingChildren) known.push({...child,parent:card.taskId});
    return rules.prepare(result,known);
  }

  // Предпросмотр не засоряет историю при каждом открытии панели.
  const signing = new WeakMap();
  function inspect(scope, keep = false) {
    const edits = keep && !current?.decision ? current?.result?.changes : [];
    const request = scope.clip ? 'Создай задачу из фрагмента' : scope.notes.length ?
      'Разбери встречу' : scope.taskId || 'Покажи сроки';
    const job = {id:crypto.randomUUID(), at:Date.now(), prompt:request, context:scope, draft:!!card, stage:'ready', preview:true};
    select(job);
    const contents = rules.collect(scope,card?.draft);
    if (!contents) {
      job.stage = 'failed';
      job.error = 'Источник изменился или удалён. Выберите его заново.';
    } else if (scope.notes.length || scope.clip || scope.taskId) {
      job.result = prepare(rules.suggest(request, contents));
      for (const change of job.result.changes) {
        if (!change.source || change.skip || !edits?.length) continue;
        const match = edits.find(p => p.source && !p.skip && p.source.id === change.source.id &&
          p.source.stickerId === change.source.stickerId && p.source.text === change.source.text &&
          p.source.index === change.source.index);
        if (match) {
          for (const key of ['selected','title','status','due','assignee','edited']) change[key] = match[key];
          job.edited = true;
        }
      }
      signing.set(job,rules.snapshot(contents,job.result.changes).then(value => { job.snapshot = value; }));
    }
  }

  function run(request,repeat = false) {
    if (!request.trim() || committing) return;
    const previous = current;
    if (!card && !context.taskId && context.project && !repeat && !/зап-\d+/i.test(request) &&
        /^(?:переведи|перенеси|поставь|измени|назначь|сними|сдвинь|заверши|закрой|разбей|начни)/i.test(request.trim())) {
      const ids = new Set([...(previous.result?.lines || []).map(l => l.id),
        ...(previous.result?.changes || []).map(p => p.applied || p.id || p.parent)].filter(Boolean));
      if (ids.size === 1) context.taskId = [...ids][0];
    }
    const job = {id:crypto.randomUUID(), at:Date.now(), prompt:request.trim(), context:structuredClone(context), draft:!!card, stage:'read'};
    jobs.unshift(job);
    select(job);
    if (!repeat) prompt('');
    const contents = rules.collect(job.context,card?.draft);
    if (!card) save();
    draw('h2');
    let proposed;
    async function step() {
      if (!jobs.includes(job) || !running(job)) return;
      if (!contents) {
        job.stage = 'failed';
        job.error = 'Источник изменился или удалён. Выберите его заново.';
      } else if (job.stage === 'read') {
        proposed = rules.suggest(request,contents);
        job.stage = 'check';
        setTimeout(step, 300);
      } else {
        const result = prepare(proposed);
        const signed = await rules.snapshot(contents,result.changes);
        if (!jobs.includes(job) || !running(job)) return;
        job.snapshot = signed;
        job.result = result;
        job.stage = 'ready';
      }
      const visible = current === job && !pane.hidden && screen === 'result';
      job.unread = !visible && !running(job);
      if (!job.draft && !running(job)) save();
      badge();
      if (visible) {
        const typing = document.activeElement === q('#agent-prompt');
        if ((job.error || needsInput(job.result)) && !text) prompt(request);
        const stopping = document.activeElement === q('[data-stop]') && running(job);
        draw(typing || job.result?.help ? '#agent-prompt' : stopping ? '[data-stop]' : 'h2');
      }
    }
    setTimeout(step,300);
  }

  async function decide(apply) {
    const job = current;
    if (!pending(job) || committing) return;
    const changes = job.result.changes;
    const taking = apply ? changes.filter(p => p.selected && !p.skip) : [];
    if (apply && (!taking.length || editing >= 0)) return;
    committing = true;
    const controls = q('section');
    controls.inert = true;
    try {
      if (apply) {
        await signing.get(job);
        const valid = await rules.verify(job.context,card?.draft,changes,job.snapshot);
        if (job !== current || job.decision || pane.hidden || controls !== q('section')) return;
        if (!valid) {
          if (q('[data-refresh]')) q('[data-refresh]').hidden = false;
          return warn('Источник изменился. Проверьте предложения ещё раз.');
        }
      }
      if (card && taking.some(p => (p.id || p.parent) !== card.taskId)) {
        return warn('В открытой карточке можно изменить только её поля и добавить подзадачи.');
      }
      const batch = taking.length ? rules.batch(taking) : {patch:{},applied:[]};
      if (batch.error) return warn(batch.error);
      if (card) {
        const next = {};
        const item = taking.find(p => p.id);
        if (item) Object.assign(next,{title:item.title.trim(), status:item.status, due:item.due,assignee:item.assignee});
        next.children = taking.filter(p => !p.id);
        const update = card.onApply;
        close();
        if (taking.length) update(next);
        return;
      }
      const saved = structuredClone(job.preview ? [job,...history()] : history());
      const entry = saved.find(item => item.id === job.id);
      entry.decision = apply ? 'Применено · ' + taking.length : 'Отклонено';
      delete entry.snapshot;
      delete entry.preview;
      let index = 0;
      for (const p of entry.result.changes) {
        if (apply && p.selected && !p.skip) {
          p.applied = batch.applied[index++];
          p.outcome = [NBTasks.labels[p.status],rules.dateLabel(p.due),p.assignee || 'Не назначен'].join(' · ');
        }
      }
      const failure = NB.saveProposal({...batch.patch,agentJobs:saved});
      if (failure) return warn(failure);
      if (job.preview) jobs.unshift(job);
      Object.assign(job,structuredClone(entry));
      delete job.snapshot;
      delete job.preview;
      message = '';
      editing = -1;
      if (taking.length) NB.render();
      draw('h2');
    } finally {
      controls.inert = false;
      committing = false;
    }
  }

  function source(origin,focus) {
    if (origin.stickerId && NB.state.canvas?.items.some(t => t.id === origin.stickerId)) {
      close();
      return NBBoard.show(origin.stickerId);
    }
    const index = rules.locate(origin);
    if (index === -1) return warn('Источник изменился или больше недоступен.');
    const returnToPane = !pane.hidden && narrow.matches;
    if (returnToPane) close();
    viewingSource = true;
    if (NB.state.view !== 'note' || NB.state.noteId !== origin.id) NB.go('note',origin.id);
    viewingSource = false;
    fromPage = page();
    NBNotes.reveal(index);
    if (!pane.hidden && focus) highlight(q(focus));
    if (returnToPane) {
      sourceFocus = focus;
      resume = document.createElement('button');
      resume.className = 'agent-return nb-primary';
      resume.innerHTML = NB.icon('back') + 'К разбору';
      resume.onclick = () => open();
      document.getElementById('workspace').append(resume);
    }
  }

  function positionGuide() {
    if (!guide) return;
    const from = document.querySelector('.doc-block.agent-active .agent-footnote')?.getBoundingClientRect();
    const target = q('.agent-link.agent-active')?.closest('.agent-change,.agent-line');
    guide.hidden = true;
    if (!from || !target || narrow.matches) return;
    const row = target.getBoundingClientRect();
    const bounds = q('section').getBoundingClientRect();
    const left = from.right + 2, right = row.left - 5;
    const a = from.top + from.height / 2, b = row.top + (target.matches('.agent-change') ? 24 : 17);
    if (left > bounds.left - 12 || a < document.getElementById('content').getBoundingClientRect().top ||
        a > innerHeight || b < bounds.top || b > bounds.bottom || document.querySelector('.doc-outline')?.offsetWidth) return;
    const mid = bounds.left - 6;
    const radius = Math.min(10,Math.abs(a-b)/2,mid-left,right-mid);
    const dy = Math.sign(b-a) * radius;
    guide.hidden = false;
    guide.querySelector('path').setAttribute('d',
      `M${left} ${a} H${mid-radius} q${radius} 0 ${radius} ${dy} V${b-dy} q0 ${dy} ${radius} ${dy} H${right}`);
  }

  function highlight(link) {
    if (link?.classList.contains('agent-active')) return;
    guide?.remove();
    guide = null;
    document.querySelector('.doc-block.agent-active')?.classList.remove('agent-active');
    q('.agent-active')?.classList.remove('agent-active');
    if (!link || !link.dataset.block || narrow.matches) return;
    const block = document.querySelector('.doc-content')?.children[link.dataset.block];
    if (!block) return;
    block.classList.add('agent-active');
    link.classList.add('agent-active');
    guide = document.createElement('div');
    guide.className = 'agent-guide';
    guide.setAttribute('aria-hidden','true');
    guide.innerHTML = '<svg width="100%" height="100%"><path pathLength="1"/></svg>';
    document.body.append(guide);
    positionGuide();
  }

  // Сноски живут рядом с полем редактора. Они не входят в текст и не создают блоков.
  function marks() {
    highlight();
    const cache = new Map();
    const doc = document.querySelector('.doc-content');
    doc?.querySelectorAll('.agent-footnote').forEach(b => b.remove());
    function attach(origin,label,hint,open,link) {
      if (!doc || !origin || origin.id !== NB.state.noteId) return;
      const index = rules.locate(origin,cache);
      const row = doc.children[index];
      if (!row || row.querySelector('.agent-footnote')) return;
      const b = document.createElement('button');
      b.className = 'agent-footnote';
      b.textContent = label || '§' + (index+1);
      b.title = hint;
      b.setAttribute('aria-label',hint);
      b.onclick = open;
      if (link) {
        b.onpointerenter = b.onfocus = () => highlight(link);
        b.onpointerleave = b.onblur = () => highlight();
      }
      row.append(b);
    }
    if (doc) for (const t of NB.state.tasks) {
      if (t.origin) attach(t.origin,t.id,'Открыть ' + t.id + ' · ' + t.title,() => NB.openTask(t.id));
    }
    if (pane.hidden || screen !== 'result' || !current?.result) return;
    for (const link of pane.querySelectorAll('[data-source]')) {
      const item = current.result[link.dataset.type][link.dataset.source];
      const origin = item.source;
      const local = doc && origin.id === NB.state.noteId && !narrow.matches;
      const index = rules.locate(origin,cache);
      const number = origin.stickerId ? 'Стикер' : index < 0 ? 'Источник изменился' : '§' + (index+1);
      link.firstElementChild.textContent = number;
      link.lastElementChild.hidden = Boolean(local || origin.stickerId);
      link.setAttribute('aria-label','Открыть источник · ' + origin.name + ' · ' + number.replace('§','Блок '));
      delete link.dataset.block;
      if (local && index >= 0) {
        link.dataset.block = index;
        attach(origin,'','Показать в разборе · ' + (item.title || item.text),() => link.focus(),link);
      }
    }
  }

  function back() {
    if (screen === 'clear') {
      screen = 'history';
      return draw('[data-clear]');
    }
    if (screen !== 'result') {
      const target = screen === 'sources' ? '[data-sources]' : '[data-history]';
      if (screen === 'sources') message = '';
      screen = 'result';
      return draw(target);
    }
    if (editing >= 0) {
      const row = editing;
      editing = -1;
      return draw(`[data-edit="${row}"]`,true);
    }
    close();
  }

  pane.addEventListener('click', event => {
    const b = event.target.closest('button');
    if (!b) return;
    const a = b.dataset, job = current;
    if ('agentClose' in a) return close();
    if ('create' in a) {
      close();
      return NB.newTask();
    }
    if ('commands' in a) return toggleCommands();
    if ('reword' in a) {
      if (!text) prompt(job.prompt);
      draw('#agent-prompt',true);
      return;
    }
    if ('example' in a) return run(commands()[a.example],true);
    if ('back' in a || 'editCancel' in a) return back();
    if ('parts' in a) {
      const list = document.getElementById(b.getAttribute('aria-controls'));
      list.hidden = !list.hidden;
      b.setAttribute('aria-expanded',!list.hidden);
      return;
    }
    if ('repeat' in a) return run(job.prompt,true);
    if ('split' in a) return run('Разбей на подзадачи');
    if ('selectAll' in a) return setSelection(pane.querySelectorAll('[data-field=selected]'), !!q('[data-field=selected]:not(:checked)'));
    if ('apply' in a || 'reject' in a) return decide('apply' in a);
    if ('source' in a) return source(job.result[a.type][a.source].source,`[data-source="${a.source}"][data-type="${a.type}"]`);
    if ('taskRef' in a) {
      const id = a.taskRef;
      const agent = {
        jobId:job.id, unsaved:job.preview ? job : null,
        index:taskLinks(id).indexOf(b), scrollTop:q('section').scrollTop
      };
      if (task(id)) {
        close();
        return NB.openTask(id, () => returnToResult({id, agent}));
      }
      if (!NB.openStoredTask({id, agent})) warn('Задача недоступна.');
      return;
    }
    if ('edit' in a) {
      if (editing === +a.edit) return back();
      editing = +a.edit;
      draw('[data-field=title]',true);
      return;
    }
    if ('stop' in a) {
      job.stage = 'stopped';
      if (!text) prompt(job.prompt);
      if (!card) save();
    } else if ('job' in a) select(jobs.find(j => j.id === a.job));
    else if ('history' in a) screen = 'history';
    else if ('clear' in a) screen = 'clear';
    else if ('confirmClear' in a) {
      const error = NB.saveProposal({agentJobs:[]});
      if (error) return warn(error);
      jobs = [];
      inspect(pageContext());
      screen = 'history';
    } else if ('new' in a) inspect(card ? job.context : pageContext());
    else if ('sources' in a) {
      screen = 'sources';
      message = '';
    } else if ('include' in a) inspect({...context,notes:[...context.notes,a.include]},true);
    else if ('refresh' in a) inspect(context,true);
    else if ('done' in a) {
      const next = readSources();
      if (!names(next).length) return warn('Выберите хотя бы один источник.');
      inspect(next,true);
    } else return;
    draw(screen === 'sources' ? '[data-kind]' : screen === 'clear' ? 'footer [data-back]' :
      screen === 'result' && current.preview && (!narrow.matches || 'new' in a) ? '#agent-prompt' : 'h2');
  });

  pane.addEventListener('submit', e => {
    e.preventDefault();
    if (e.target.matches('.agent-compose')) return run(text);
    if (e.target.matches('.agent-clarify')) return reviewAnswer(e.target);
    const change = current.result.changes[editing];
    const title = q('[data-field=title]');
    if (!title.value.trim()) {
      warn('Заполните название задачи.');
      return title.focus();
    }
    for (const el of e.target.querySelectorAll('[data-field]')) change[el.dataset.field] = el.value.trim();
    change.edited = current.edited = true;
    message = '';
    if (!current.preview && !card) save();
    back();
    const footer = q('.agent-decision');
    if (footer && footer.getBoundingClientRect().bottom - document.activeElement.getBoundingClientRect().top <
        q('section').clientHeight - 28) footer.scrollIntoView({block:'nearest'});
  });

  pane.addEventListener('input', e => {
    const el = e.target;
    if (screen === 'sources') {
      const group = el.closest('.agent-group');
      if (group) syncGroup(group,el);
      return warn('');
    }
    if (el.form?.matches('.agent-clarify')) {
      readAnswer(el.form);
      warn('');
      return;
    }
    if (el.id === 'agent-prompt') {
      prompt(el.value);
      q('.agent-compose [type=submit]').disabled = !text.trim();
    }
    if (el.type === 'date') el.nextElementSibling.textContent = rules.dateLabel(el.value);
    if (el.dataset.field === 'selected') setSelection([el],el.checked);
  });

  for (const name of ['focusin','pointerover']) {
    pane.addEventListener(name,e => highlight(e.target.closest('[data-source]') ||
      e.target.closest('.agent-change,.agent-line')?.querySelector('[data-source]')));
  }
  pane.addEventListener('pointerleave',() => highlight());
  pane.addEventListener('focusout',() => highlight());
  pane.addEventListener('keydown',e => {
    if (e.isComposing) return;
    if (e.repeat && (e.key === 'Escape' || e.key === 'Enter' && e.target.matches('[data-task-ref]'))) return e.preventDefault();
    if (e.key === '/' && e.target.id === 'agent-prompt' && !text) {
      e.preventDefault();
      return toggleCommands();
    }
    if (q('#agent-commands:not([hidden])')) {
      if (e.key === 'Escape') {
        e.preventDefault();
        return toggleCommands();
      }
      if (['ArrowUp','ArrowDown'].includes(e.key)) {
        e.preventDefault();
        const list = Array.from(pane.querySelectorAll('[data-example]'));
        list[(list.indexOf(e.target) + (e.key === 'ArrowUp' ? -1 : 1) + list.length) % list.length].focus();
        return;
      }
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      back();
    }
    if (e.key === 'Enter' && !e.isComposing && e.target.id === 'agent-prompt' && !e.shiftKey) {
      e.preventDefault();
      run(text);
    }
  });
  overlay.addEventListener('close',() => {
    if (!overlay.open && pane.parentNode === overlay) close();
  });
  return {init, mark, marks, open, close, source, badge, pageChanged, returnToResult};
})();
