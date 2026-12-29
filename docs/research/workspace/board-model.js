(() => {
  const uid = () => crypto.randomUUID();
  const box = (kind, x, y, w, h, extra = {}) => ({ id: uid(), kind, x, y, w, h, ...extra });
  const line = (kind, points, color, stroke, extra) => {
    const rect = bounds(points.map(([x, y]) => ({ x, y, w: 0, h: 0 })));
    return {
      ...rect, id: uid(), kind, color, stroke,
      points: points.map(([x, y]) => [(x - rect.x) / rect.w, (y - rect.y) / rect.h]), ...extra
    };
  };
  const task = (id, x, y) => box('task', x, y, 236, 122, { task: id });

  function bounds(items) {
    if (!items.length) return { x: 0, y: 0, w: 1, h: 1 };
    const x = Math.min(...items.map(t => t.x)), y = Math.min(...items.map(t => t.y));
    return { x, y, w: Math.max(1, Math.max(...items.map(t => t.x + t.w)) - x),
      h: Math.max(1, Math.max(...items.map(t => t.y + t.h)) - y) };
  }
  function inside(area, item) {
    return area.x <= item.x && area.y <= item.y && area.x + area.w >= item.x + item.w && area.y + area.h >= item.y + item.h;
  }

  function demo() {
    const frame = box('frame', 0, 110, 364, 356, { text: 'Варианты обложки' });
    const catalog = task('ЗАП-3', 698, 112);
    const proof = task('ЗАП-6', 698, 340);
    const first = box('sticky', 431, 98, 176, 155, { color: 'sun', tilt: 2, text: 'Оставить по 3 мм под обрезку со всех сторон.' });
    const second = box('sticky', 433, 329, 176, 155, { color: 'mint', tilt: -3, text: 'Проверить тени на матовой бумаге.' });
    return [
      frame,
      box('text', 0, 0, 500, 60, { text: 'Зимний каталог', font: 40, bold: true }),
      line('pen', [[165,55],[183,52],[216,49],[260,47],[288,47],[319,48],[302,49],[273,53],[260,56]], 'sun', 3),
      box('image', 25, 146, 184, 264, { file: 'optic', tilt: -7, title: 'СЕВЕР', subtitle: 'Зима  /  2027' }),
      box('image', 151, 171, 177, 250, { file: 'prism', tilt: 7, title: 'СЕВЕР', subtitle: 'Зима  /  2027' }),
      line('pen', [[281,442],[307,452],[336,451],[365,443],[389,426],[399,407],[399,387],[385,372],[370,373],[365,383],[374,395],[394,398],[410,391],[422,379]], 'mint', 2.5),
      line('pen', [[404,382],[422,378],[418,395]], 'mint', 2.5),
      first, second, catalog, proof,
      line('arrow', [[607,170],[698,170]], 'sun', 2, { from: first.id, to: catalog.id }),
      line('arrow', [[609,400],[698,400]], 'mint', 2, { from: second.id, to: proof.id }),
      line('arrow', [[816,234],[816,340]], 'ink', 1.5, { from: catalog.id, to: proof.id, dashed: true })
    ];
  }

  function data() {
    return NB.state.canvas ??= { items: NB.state.demo === false ? [] : demo() };
  }

  const histories = new WeakMap();
  function history() {
    const board = data();
    if (!histories.has(board)) histories.set(board,{ past:[], future:[] });
    return histories.get(board);
  }
  function remember(before) {
    const { past, future } = history();
    past.push(before);
    if (past.length > 50) past.shift();
    future.length = 0;
  }

  function point(item, p) {
    return { x: item.x + item.w * p[0], y: item.y + item.h * p[1] };
  }
  const center = item => point(item, [.5,.5]);
  function edge(item, target) {
    const c = center(item);
    const dx = target.x - c.x, dy = target.y - c.y;
    const divisor = Math.max(Math.abs(dx) * 2 / item.w, Math.abs(dy) * 2 / item.h, .01);
    return { x: c.x + dx / divisor, y: c.y + dy / divisor };
  }
  function reconnect(items) {
    const byId = new Map(items.map(item => [item.id, item]));
    for (const item of items) {
      if (!item.from && !item.to) continue;
      const from = byId.get(item.from), to = byId.get(item.to);
      const start = from ? center(from) : point(item, item.points[0]);
      const end = to ? center(to) : point(item, item.points[1]);
      const a = from ? edge(from, end) : start, b = to ? edge(to, start) : end;
      const { x, y, w, h, points } = line(item.kind, [[a.x,a.y], [b.x,b.y]]);
      Object.assign(item, { x, y, w, h, points });
    }
  }

  function drawing(item) {
    const points = item.points.map(([x,y]) => [x * item.w, y * item.h]);
    const [x,y] = points[0], [u,v] = points.at(-1);
    let path = `M${x},${y}`;
    for (let i = 1; i < points.length - 1; i++) {
      const [px, py] = points[i], [qx, qy] = points[i + 1];
      path += `Q${px},${py} ${(px + qx) / 2},${(py + qy) / 2}`;
    }
    path += `L${u},${v}`;
    const head = item.kind === 'arrow' ?
      `<path transform="translate(${u} ${v}) rotate(${Math.atan2(v-y,u-x) * 180 / Math.PI})" d="M-10,-5L0,0L-10,5"/>` : '';
    return `<svg width="100%" height="100%" stroke="currentColor" fill="none" stroke-width="${item.stroke}"
      stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
      <path d="${path}" ${item.dashed ? 'stroke-dasharray="6 7"' : ''}/>${head}
      <path class="board-hit" d="${path}" stroke="transparent" stroke-width="${Math.max(14, item.stroke)}"/>
    </svg>`;
  }

  function taskLink(item) {
    if (!item.task && item.kind !== 'sticky') return;
    const match = item.task ? task => task.id === item.task : task => task.origin?.stickerId === item.id;
    const task = NB.state.tasks.find(match);
    return task ? {id:task.id, task} : NB.storedLink('Tasks', match);
  }
  function taskCard(item) {
    const link = taskLink(item);
    if (!link) return `<span>${NB.esc(item.task)}</span><strong>Задача недоступна</strong>`;
    if (link.status) {
      const title = NB.esc(link.title);
      return `<span>${NB.esc(link.id)}${NB.icon('northeast', 14)}</span>
        <strong title="${title}">${title}</strong>
        <span>${NB.icon(link.view, 15)}${link.status}</span>`;
    }
    const {task} = link;
    const date = task.due && new Date(task.due + 'T12:00:00').toLocaleDateString('ru', { day: 'numeric', month: 'short' });
    return `<span>${NB.statusIcon(task.status)}${NB.esc(task.id)}${NB.icon('expand', 13)}</span>
      <strong>${NB.esc(task.title)}</strong><span>${date ? NB.icon('calendar', 14) + date : 'Без срока'}${NB.avatar(task.assignee)}</span>`;
  }

  function markup(item) {
    const { esc, icon, avatar } = NB;
    if (item.kind === 'task') return taskCard(item);
    if (item.kind === 'image') {
      const src = NBMedia.photo(item.file);
      if (!src) return 'Нет изображения';
      return `<img alt="${esc(item.title || NBMedia.file(item.file)?.name)}" draggable="false" src="${src}">` +
        (item.title ? `<strong>${esc(item.title)}</strong><small>${esc(item.subtitle)}</small>` : '');
    }
    if (item.kind === 'file') return icon('file', 18) + esc(NBMedia.file(item.file)?.name || 'Вложение');
    if (item.kind === 'link') return icon('link', 18) + esc(item.text);
    if (item.kind === 'note') {
      const page = NB.pageLink(item.note);
      if (!page) return icon('file', 18) + 'Страница недоступна';
      const status = page.status ? `<small>${page.status}</small> ` : '';
      return icon(page.status ? page.view : 'file', 18) +
        `<span title="${esc(page.title)}">${status}<span>${esc(page.title)}</span></span>`;
    }
    if (item.kind === 'comment') return avatar(item.author);
    if (item.kind === 'frame') return `<span>${esc(item.text || 'Фрейм')}</span>`;
    return esc(item.text);
  }

  function node(item) {
    const el = document.createElement('div');
    el.className = 'board-item board-' + item.kind;
    el.dataset.id = item.id;
    if (item.kind === 'task') {
      el.dataset.taskId = item.task;
      el.dataset.sheen = '';
    }
    if (item.kind === 'comment') el.title = item.text;
    if (!item.points) el.innerHTML = markup(item);
    position(el, item);
    return el;
  }
  function position(el, item) {
    const { x, y, w, h, color = 'ink', tilt = 0, font = 18, bold } = item;
    Object.assign(el.style, {
      left: x + 'px', top: y + 'px', width: w + 'px', height: h + 'px',
      rotate: tilt + 'deg', fontSize: item.font ? font + 'px' : '', fontWeight: bold ? 680 : ''
    });
    el.style.setProperty('--paint', `var(--board-${color})`);
    if (item.points) el.innerHTML = drawing(item);
  }

  function preview(frameId) {
    const { items } = data();
    const frame = items.find(t => t.kind === 'frame' && t.id === frameId);
    const parts = frame ? items.filter(t => t !== frame && inside(frame, t)) : items;
    const box = frame || bounds(parts);
    const preview = document.createElement('div');
    preview.className = 'board-preview board-palette';
    const stage = document.createElement('div');
    stage.className = 'board-stage';
    preview.append(stage);
    for (const item of parts) stage.append(node(item));
    const resize = new ResizeObserver(() => {
      if (!preview.isConnected) return resize.disconnect();
      const scale = Math.min((preview.clientWidth - 28) / box.w, (preview.clientHeight - 38) / box.h);
      stage.style.transform = `translate(${preview.clientWidth/2}px,${preview.clientHeight/2}px) scale(${scale}) translate(${-center(box).x}px,${-center(box).y}px)`;
    });
    resize.observe(preview);
    return preview;
  }

  function pageForFrame(frame) {
    const blocks = [];
    const tasks = new Set();
    const parts = data().items.filter(t => t !== frame && inside(frame, t)).sort((a,b) => a.y - b.y || a.x - b.x);
    for (const item of parts) {
      if (item.kind === 'task' && !tasks.has(item.task)) {
        tasks.add(item.task);
        blocks.push({ kind: 'task', id: item.task });
      } else if (item.file) {
        blocks.push({ kind: item.kind, file: item.file });
      } else if (item.text) {
        blocks.push({ kind: item.kind === 'text' && item.bold ? 'heading' : 'paragraph', text: NB.esc(item.text) });
      }
    }
    blocks.push({ kind: 'board', frame: frame.id });
    const note = { id: uid(), parent: null, title: frame.text || 'Фрейм', date: new Date().toLocaleDateString('sv-SE'), blocks };
    NB.state.notes.push(note);
    frame.note = note.id;
    NB.save(true);
    NB.go('note', note.id);
  }

  let focusId;
  function show(id) {
    focusId = id;
    NB.go('board');
  }
  function placeBlock(block, note) {
    const { items } = data();
    if (block.kind === 'board') return show(block.frame);
    const existing = block.kind === 'task' && items.find(t => t.task === block.id);
    if (existing) return show(existing.id);
    const area = bounds(items);
    const x = area.x + area.w + 48, y = area.y + 60;
    let item;
    if (block.kind === 'task') item = task(block.id, x, y);
    else if (block.file) item = box(block.kind, x, y, 268, block.kind === 'image' ? 185 : 68, { file: block.file });
    else {
      const text = block.cells ? block.cells.map(row => row.join('  ')).join('\n') :
        NB.plainText((block.text || '').replaceAll('<br>', '\n'));
      const lines = text.split('\n').reduce((n,line) => n + Math.max(1, Math.ceil(line.length / 17)), 0);
      item = box('sticky', x, y, 240, Math.max(154, lines * 24 + 45), { color: 'sun', text });
      item.sourceBlock = block.uid ??= uid();
    }
    item.source = note.id;
    remember(structuredClone(items));
    items.push(item);
    NB.save(true);
    show(item.id);
  }

  window.NBBoard = {
    data, history, remember, task, box, line, bounds, center, inside, reconnect, node, position,
    preview, pageForFrame, placeBlock, show, taskLink,
    takeFocus() {
      const id = focusId;
      focusId = undefined;
      return id;
    }
  };
})();
