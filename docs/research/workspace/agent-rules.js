window.NBAgentRules = (() => {
  const normalize = value => value.trim().replace(/\s+/g, ' ').toLowerCase().replaceAll('ё', 'е');
  const short = text => text.length > 250 ? text.slice(0, 247) + '…' : text;
  const day = date => new Intl.DateTimeFormat('sv-SE').format(date);
  const dateLabel = value => value ? new Date(value + 'T12:00:00').toLocaleDateString('ru') : 'Без срока';

  function locate(origin, cache = new Map()) {
    if (!origin?.id || !origin.text) return -1;
    if (!cache.has(origin.id)) {
      const note = NB.state.notes.find(n => n.id === origin.id);
      const blocks = note?.blocks.map(b => NB.plainText(b.text || '')) || [];
      const exact = new Map();
      blocks.forEach((text, index) => {
        const key = text.trim();
        exact.set(key, exact.has(key) ? -1 : index);
      });
      cache.set(origin.id, {blocks, exact});
    }
    const {blocks, exact} = cache.get(origin.id);
    if (origin.kind !== 'quote') return exact.get(origin.text) ?? -1;
    const lines = origin.text.split('\n');
    let found = -1;
    for (let index = 0; index + lines.length <= blocks.length; index++) {
      if (!blocks[index].includes(lines[0])) continue;
      if (lines.length > 1 && !blocks.slice(index,index + lines.length).join('\n').includes(origin.text)) continue;
      if (found !== -1) return -1;
      found = index;
    }
    return found;
  }

  function dateIn(text, today) {
    const relative = text.match(/послезавтра|завтра|сегодня|через (\d{1,3}) (?:день|дня|дней)/);
    if (relative) {
      const local = new Date(today);
      local.setDate(local.getDate() + Number(relative[1] ?? ['сегодня','завтра','послезавтра'].indexOf(relative[0])));
      return day(local);
    }
    const iso = text.match(/\b(\d{4}-\d\d-\d\d)\b/);
    const ru = text.match(/\b(\d{1,2})\.(\d{1,2})\.(\d{4})\b/);
    const words = text.match(/\b(\d{1,2}) (января|февраля|марта|апреля|мая|июня|июля|августа|сентября|октября|ноября|декабря)(?: (\d{4}))?/);
    const pad = value => String(value).padStart(2, '0');
    let value = iso?.[1];
    if (ru) value = `${ru[3]}-${pad(ru[2])}-${pad(ru[1])}`;
    if (words) {
      const month = 'января февраля марта апреля мая июня июля августа сентября октября ноября декабря'.split(' ').indexOf(words[2]) + 1;
      const tail = `-${pad(month)}-${pad(words[1])}`;
      const year = today.getFullYear();
      value = (words[3] || year + (year + tail < day(today) ? 1 : 0)) + tail;
    }
    const parsed = new Date(value + 'T12:00:00');
    if (Number.isFinite(+parsed) && day(parsed) === value) return value;
  }

  function collect(context, draft) {
    const { tasks, notes, canvas, project } = NB.state;
    const documents = [], blocks = [], selected = [];
    for (const id of context.notes) {
      const note = notes.find(n => n.id === id);
      if (!note) return;
      documents.push(note.title);
      note.blocks.forEach((block, index) => {
        const text = NB.plainText(block.text ?? '').trim();
        if (text) blocks.push({ id, index, name:note.title, kind:block.kind, checked:block.checked, text });
      });
    }
    const clip = context.clip;
    if (clip) {
      if (clip.stickerId) {
        const item = canvas?.items.find(i => i.id === clip.stickerId);
        if (!item?.text?.includes(clip.text)) return;
        blocks.push({ ...clip, kind:'quote', name:'Доска' });
      } else {
        const note = notes.find(n => n.id === clip.id);
        if (!note || clip.index < 0) return;
        const blocksInRange = note.blocks.slice(clip.index, clip.index + clip.text.split('\n').length);
        const text = blocksInRange.map(block => NB.plainText(block.text || '')).join('\n');
        if (!text.includes(clip.text)) return;
        blocks.push({ ...clip, kind:'quote', name:note.title });
      }
    }
    if (context.taskId && !tasks.some(t => t.id === context.taskId)) return;
    for (const task of tasks) {
      if (!context.project && task.id !== context.taskId) continue;
      const current = draft && task.id === context.taskId ? draft : task;
      const {id, title, status, assignee, start, due, description, depends} = current;
      selected.push({id, title, status, assignee, start, due, description, depends:[...depends]});
    }
    return { project:context.project ? project : '', documents, blocks, tasks:selected, taskId:context.taskId };
  }

  function meeting(input, result, ask) {
    const decisions = /решени/.test(ask);
    const create = !decisions && !/резюме/.test(ask);
    if (!input.blocks.length) {
      result.summary = 'Выберите заметку с текстом или передайте выделение из редактора.';
      return;
    }
    const seen = new Set();
    for (const block of input.blocks) {
      const { kind, text, id, index, name, stickerId } = block;
      if (kind === 'heading' || kind === 'code' || block.checked) continue;
      const source = { id, index, name, stickerId, text, kind };
      const question = text.endsWith('?');
      const action = !question && (kind === 'check' ||
        /^(задача|поручение|сделать|нужно|необходимо|todo)\s*[: ]/i.test(text) ||
        (kind === 'bullet' || kind === 'number') && /^[а-яё]+(?:ть|ти|чь)\s/i.test(text));
      if (create && action) {
        result.changes.push({ source, title:short(text.replace(/^(задача|поручение|сделать|нужно|необходимо|todo)\s*:\s*/i,'')) });
        continue;
      }
      const decision = !question && /^(решили|согласовали|решено|оставляем|договорились|утвердили|выбрали|решение)(?:\s|:)/i.test(text);
      if (decisions && !decision) continue;
      const label = decision ? 'Решение' : question ? 'Открытый вопрос' : action ? 'Поручение' : 'Главное';
      if (label === 'Главное' && seen.has(id)) continue;
      seen.add(id);
      result.lines.push({label, text, source});
    }
    const count = result.changes.length;
    result.summary = decisions ? result.lines.length ? 'Решения · ' + result.lines.length : 'Явных решений в выбранном тексте нет.' :
      create && count ? `Пункты для задач · ${count}` :
      result.lines.length ? 'Выдержки из материалов' : 'В выбранных блоках нет открытых поручений или тезисов.';
  }

  function report(input, result, ask, today, id, status) {
    const byId = new Map(input.tasks.map(t => [t.id,t]));
    let rows = input.tasks.filter(t => !id || t.id === id);
    if (/мои|у меня|мне/.test(ask)) rows = rows.filter(t => t.assignee === NB.state.people[0]);
    const done = rows.filter(t => t.status === 'done').length;
    const deadlines = /срок|дедлайн|просроч|риск/.test(ask);
    const blockers = /блок|меша|зависим|риск/.test(ask);
    const due = dateIn(ask, today);
    for (const task of rows.sort((a,b) => (a.due || 'z').localeCompare(b.due || 'z'))) {
      if (status ? task.status !== status : task.status === 'done' && !id) continue;
      const late = task.due && task.due < day(today) && task.status !== 'done';
      if (ask.includes('просроч') && !late || due && task.due !== due) continue;
      const open = task.depends.filter(key => byId.has(key) && byId.get(key).status !== 'done');
      const outside = task.depends.filter(key => !byId.has(key));
      if (blockers && !open.length && !outside.length && !deadlines && !id) continue;
      const label = [NBTasks.labels[task.status],task.assignee,late ? 'Срок прошёл' : '', dateLabel(task.due)].filter(Boolean).join(' · ');
      const reason = outside.length ? 'Вне выборки ' + outside.join(', ') + '. Добавьте проект для проверки.' : '';
      const links = task.depends.map(key => byId.get(key)).filter(Boolean).map(({id,status}) => ({
        id, label:(status === 'done' ? 'Завершена' : 'Ожидает') + ' · ' + id + ' · ' + NBTasks.labels[status]
      }));
      result.lines.push({id:task.id, text:task.title, label, reason, links});
    }
    result.summary = !rows.length ? 'В выбранных источниках нет подходящих задач.' :
      !result.lines.length ? 'Задачи проверены. Совпадений нет.' :
      blockers && id ? !result.lines[0].links.some(link => byId.get(link.id).status !== 'done') ?
        result.lines[0].reason ? 'Для проверки нужны связанные задачи' : 'Открытых зависимостей нет' : 'Что задерживает ' + id :
      status || blockers || deadlines ? 'Найдено задач · ' + result.lines.length :
      `Готово ${done} из ${rows.length}`;
  }

  function assignee(ask) {
    if (/^(сними|убери) исполнител/.test(ask)) return '';
    if (/(?:^| )(?:на меня|мне|меня)(?: |$)/.test(ask)) return NB.state.people[0];
    const words = ask.match(/[а-яa-z-]+/g) || [];
    const people = NB.state.people.filter(name => {
      const first = normalize(name).split(' ')[0];
      const forms = [first, first.endsWith('а') ? first.slice(0,-1) + 'е' : first + 'у',
        first.endsWith('а') ? first.slice(0,-1) + 'у' : first + 'а'];
      return words.some(w => forms.includes(w));
    });
    if (people.length === 1) return people[0];
  }

  function fromClip(block, result) {
    if (!block) result.summary = 'Выделите текст в заметке или откройте NervBot из стикера.';
    else result.changes.push({title:short(block.text),source:block});
  }

  function subtasks(task, steps, result) {
    if (!task) {
      result.summary = 'Выберите задачу в источниках или укажите её номер.';
      return;
    }
    const items = (steps ?? task.description ?? '').split(/[;\n]+/)
      .map(line => line.trim().replace(/^(?:[-*•]|\d+[.)])\s+/, ''));
    const pieces = steps == null ? items.flatMap(line =>
      line.split(/[.!?]+\s+|\s+и\s+(?=[а-яё]+(?:ть|ти|чь)(?:\s|$))/iu)) : items;
    const titles = pieces.map(text => text.trim().replace(/[.!?]+$/, '')).filter(Boolean);
    if (!titles.length || steps == null && titles.length === 1) {
      result.help = true;
      result.summary = 'Добавьте шаги в описание ' + task.id + ' или перечислите их в поручении после двоеточия. Разделяйте шаги точкой с запятой или переносом строки.';
      return;
    }
    result.summary = (steps == null ? 'Подзадачи по описанию ' : 'Подзадачи для ') + task.id;
    for (const title of titles) {
      result.changes.push({parent:task.id, title:title[0].toUpperCase() + title.slice(1)});
    }
  }

  function suggest(prompt, input, today = new Date()) {
    const split = prompt.trim().match(/^((?:разбей|раздели|разложи|подзадачи)[^:]*)(?::(.*))?$/isu);
    const ask = normalize(split?.[1] ?? prompt);
    const result = { lines:[], changes:[], summary:'' };
    const ids = [...new Set(ask.match(/зап-\d+/g)?.map(s => s.toUpperCase()))];
    const target = ids[0] || input.taskId;
    const task = input.tasks.find(t => t.id === target);
    const status = /в работу|в работе|начни/.test(ask) ? 'doing' : /выполнению/.test(ask) ? 'todo' :
      /бэклог|беклог/.test(ask) ? 'backlog' : /готово|готовые|заверши|закрой/.test(ask) ? 'done' : '';
    const create = prompt.trim().match(/^(?:создай|создать|добавь|добавить|заведи)\s+задачу(?:\s*[:«"]\s*|\s+)(.+)/isu);
    const meetingRequest = /встреч|протокол|заметк|выделени|материал|резюме|решени/.test(ask);
    if (/^(создай|создать|добавь|задача).*из (выделени|стикер|текст|фрагмент)/.test(ask)) {
      const block = input.blocks.find(b => b.stickerId || b.kind === 'quote') || (input.blocks.length === 1 && input.blocks[0]);
      fromClip(block, result);
    } else if (create) {
      const title = create[1].trim().replace(/[»"]$/, '');
      result.changes.push({title});
    } else if (ids.length > 1) {
      result.summary = 'Укажите один номер задачи в поручении.';
    } else if (target && !task) {
      result.summary = `Добавьте ${target} или проект в источники. Архивные задачи недоступны.`;
    } else if (split || /подзадач/.test(ask)) {
      subtasks(task, split?.[2], result);
    } else if (/^(назначь|назначить)/.test(ask) && !ask.includes('срок') || /исполнител/.test(ask)) {
      const person = assignee(ask);
      if (!task) result.summary = 'Выберите одну задачу в источниках или укажите её номер.';
      else if (person == null) result.summary = 'Укажите одно имя из команды. ' + NB.state.people.join(', ') + '.';
      else if (task.assignee === person) result.summary = 'Исполнитель уже указан верно.';
      else result.changes.push({id:task.id, title:task.title, status:task.status, due:task.due, assignee:person});
    } else if (/^(?:переведи|заверши|закрой|начни|перенеси|сдвинь|срок|статус)\s/.test(ask) ||
      /^(?:измени|поменяй|установи|поставь|назначь|сними|убери)\s/.test(ask) && (status || /срок|статус/.test(ask) || dateIn(ask,today)) ||
      /^зап-\d+ (?:в |срок|статус)/.test(ask)) {
      const due = /^(сними|убери) срок/.test(ask) ? '' : dateIn(ask, today);
      if (!task) result.summary = 'Добавьте задачу в источники или укажите её номер.';
      else if (due == null && (!status || ask.includes('срок'))) result.summary = 'Укажите статус или дату. Подойдут «В работе», «Готово», «завтра» и ДД.ММ.ГГГГ.';
      else if ((!status || task.status === status) && (due == null || due === task.due)) result.summary = 'Эти значения уже стоят в ' + target + '.';
      else result.changes.push({ id:task.id, title:task.title, status:status || task.status, due:due ?? task.due, assignee:task.assignee });
    } else if (/^(создай|создать|добавь|задача)/.test(ask) && input.blocks.length === 1) {
      fromClip(input.blocks[0], result);
    } else if (meetingRequest || input.blocks.length && /разбери|итог/.test(ask) && !target) {
      meeting(input, result, ask);
    } else if (/сводк|задач|срок|дедлайн|риск|просроч|блок|меша|зависим|обзор|статус|проект|план|покажи|в работе/.test(ask) || target && ask === target.toLowerCase()) {
      report(input, result, ask, today, target, status);
    } else {
      result.help = true;
      result.summary = 'Такого поручения пока нет. Откройте «Команды» и выберите действие для текущих источников.';
    }
    for (const proposal of result.changes) {
      if (proposal.id) {
        proposal.before = { title:task.title, status:task.status, assignee:task.assignee, start:task.start, due:task.due };
        continue;
      }
      proposal.status = NB.state.prefs.status;
      proposal.assignee = NB.state.prefs.assign ? NB.state.people[0] : '';
      proposal.due = '';
      proposal.request = JSON.stringify([proposal.parent, proposal.source?.id || proposal.source?.stickerId, normalize(proposal.title)]);
    }
    return result;
  }

  function duplicate(proposal, tasks) {
    return !proposal.id && tasks.find(t =>
      proposal.source?.stickerId && proposal.source.stickerId === t.origin?.stickerId ||
      (t.parent || '') === (proposal.parent || '') &&
      (proposal.request && proposal.request === t.request || normalize(t.title) === normalize(proposal.title)));
  }

  function prepare(result, tasks) {
    const known = tasks.slice();
    for (const change of result.changes) {
      const match = duplicate(change, known);
      if (match) {
        if (match.id) change.existingId = match.id;
        change.skip = match.id ? 'Уже есть ' + match.id : 'Повтор предложения';
      } else known.push(change);
      change.selected = !match;
    }
    if (!result.summary) result.summary = result.changes[0]?.id ? 'Правка задачи' : 'Новая задача';
    return result;
  }

  function batch(changes) {
    const { state } = NB;
    const tasks = structuredClone(state.tasks), inbox = [...state.inbox];
    let nextTask = state.nextTask;
    const applied = [];
    for (const p of changes) {
      const title = p.title.trim();
      if (!title) return {error:'Заполните название задачи.'};
      if (p.due && p.before?.start > p.due) return {error:'Срок раньше даты начала задачи. Выберите другую дату.'};
      if (!Object.hasOwn(NBTasks.labels,p.status)) return {error:'Выберите статус задачи.'};
      if (p.assignee && !state.people.includes(p.assignee)) return {error:'Исполнитель недоступен. Выберите участника команды.'};
      if (duplicate(p, [...tasks, ...state.archivedTasks, ...state.trashedTasks])) return {error:'Задача уже есть. Снимите выбор или измените название.'};
      let task;
      if (p.id) {
        task = tasks.find(t => t.id === p.id);
        if (!task || !NBTasks.update(task, {title,status:p.status,due:p.due,assignee:p.assignee}, 'NervBot')) return {error:'Изменений нет. Проверьте выбранный вариант.'};
      } else {
        if (p.parent && !tasks.some(t => t.id === p.parent)) return {error:'Родительская задача недоступна.'};
        task = {id:'ЗАП-' + nextTask++, title, status:p.status, due:p.due, start:'', description:'',
          parent:p.parent || '', depends:[], tags:[], priority:'none', request:p.request, assignee:p.assignee};
        if (p.source?.id || p.source?.stickerId) task.origin = p.source;
        NBTasks.recordCreation(task, 'NervBot', tasks);
        tasks.push(task);
      }
      applied.push(task.id);
      if (state.prefs.events) inbox.unshift({id:task.id, action:p.id ? 'Задача изменена' : 'Задача создана', read:false, date:Date.now()});
    }
    return {applied, patch:{tasks, nextTask, inbox}};
  }

  // В историю попадают только цитаты и отпечатки использованных блоков или задач.
  function input(contents, change) {
    if (!contents) return;
    const id = change.id || change.parent;
    if (id) return contents.tasks.find(t => t.id === id);
    const source = change.source;
    if (!source) return null;
    return contents.blocks.find(b => b.id === source.id && b.index === source.index &&
      b.stickerId === source.stickerId && b.text === source.text);
  }

  async function signature(value) {
    const bytes = new TextEncoder().encode(JSON.stringify(value));
    const hash = await crypto.subtle.digest('SHA-256', bytes);
    return btoa(String.fromCharCode(...new Uint8Array(hash)));
  }

  function snapshot(contents, changes) {
    return Promise.all(changes.map(change => signature(input(contents, change))));
  }

  async function verify(context, draft, changes, saved) {
    const selected = changes.filter(p => p.selected && !p.skip);
    if (!selected.length || !Array.isArray(saved)) return false;
    const notes = context.notes.filter(id => selected.some(p => p.source?.id === id));
    const clip = selected.some(p => p.source?.kind === 'quote') ? context.clip : undefined;
    const task = selected.find(p => p.id || p.parent);
    const scope = {notes, clip, project:context.project && !!task, taskId:task?.id || task?.parent};
    const read = () => {
      const contents = collect(scope, draft);
      return selected.map(p => input(contents, p));
    };
    const before = read();
    if (before.includes(undefined)) return false;
    const hashes = await Promise.all(before.map(signature));
    return hashes.every((hash,i) => hash === saved[changes.indexOf(selected[i])]) &&
      JSON.stringify(before) === JSON.stringify(read());
  }

  return {collect, suggest, prepare, batch, duplicate, dateLabel, snapshot, verify, locate};
})();
