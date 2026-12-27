// Один путь SVG перемещается между положением задачи на циферблате и её датами.
function renderOrbit(root, tasks, overview, dates) {
  const { esc, icon, state } = NB;
  const statuses = { done: 'Готово', doing: 'В работе', todo: 'К выполнению', backlog: 'Бэклог' };
  const key = task => task.start || task.due || 'z';
  const loc = new Intl.DateTimeFormat('ru', { month: 'short', day: 'numeric', timeZone: 'UTC' });
  const day = 86400000;
  const groups = Object.keys(statuses).map(s =>
    tasks.filter(t => t.status === s).sort((a,b) => key(a).localeCompare(key(b))));
  const all = groups.flat();
  const dated = all.flatMap(t => [t.start,t.due]).filter(Boolean).sort();
  const min = Date.parse(dated[0]), max = Date.parse(dated.at(-1));
  const pages = Math.ceil(all.length / 8);
  const query = selector => root.querySelector(selector);
  const startMode = dates && (!overview || state.orbitDates && all.length) ? 1 : 0;
  root.innerHTML = `
    <header>
      <h2>${overview ? 'Ход проекта' : 'Сроки'}</h2>
      ${overview && dates ? `<div class="orbit-switch" role="group" aria-label="Вид проекта">
        <button data-orbit="0">Обзор</button>
        <button data-orbit="1" ${all.length ? '' : 'disabled'}>Сроки</button>
      </div>` : ''}
    </header>
    <div class="orbit-stage">
      <div class="orbit-summary">
        <div class="orbit-dial">
          <button data-view="progress" title="Открыть канбан" class="orbit-disc"
            aria-label="Открыть канбан. Готово ${groups[0].length} из ${all.length}">
            <span><strong>${all.length ? Math.round(groups[0].length / all.length * 100) : 0}%</strong>
              <small>${groups[0].length} из ${all.length} готово</small></span>
          </button>
        </div>
        <div class="orbit-legend">${Object.entries(statuses).map(([s, name],i) =>
          `<button data-filter-status="${s}" title="Показать задачи «${name}»" aria-label="${name}, ${groups[i].length}">
            ${NB.statusIcon(s)}${name}<b>${groups[i].length}</b></button>`).join('')}
        </div>
      </div>
      <div class="orbit-calendar"><div class="orbit-axis"></div><div class="orbit-rows"></div></div>
      <svg class="orbit-plot" aria-hidden="true" fill="none" stroke-linecap="round"></svg>
    </div>
    <footer>
      <button data-view="dates">Дорожная карта ${icon('northeast',14)}</button>
      ${pages > 1 ? `<div class="orbit-nav" hidden>
        ${NB.action('back','Предыдущие задачи','data-step="-1"')}
        <small aria-live="polite"></small>
        ${NB.action('forward','Следующие задачи','data-step="1"')}
      </div>` : ''}
    </footer>`;
  const stage = query('.orbit-stage'), dial = query('.orbit-dial'), plot = query('.orbit-plot');
  const summary = query('.orbit-summary'), calendar = query('.orbit-calendar');
  const rows = query('.orbit-rows'), nav = query('.orbit-nav');
  const buttons = [...root.querySelectorAll('[data-orbit]')];
  const path = key => {
    const node = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    node.setAttribute('stroke', 'var(--' + key + ')');
    node.dataset.status = key;
    node.setAttribute('vector-effect','non-scaling-stroke');
    plot.append(node);
    return node;
  };
  const ticks = path('muted');
  // Подсвечиваем на кольце задачи из строки под указателем или клавиатурным фокусом.
  for (const button of root.querySelectorAll('[data-filter-status]')) {
    button.onpointerenter = button.onfocus = () => {
      for (const arc of plot.children) arc.classList.toggle('dim', arc !== ticks && arc.dataset.status !== button.dataset.filterStatus);
    };
    button.onpointerleave = button.onblur = () => {
      for (const arc of plot.children) arc.classList.remove('dim');
    };
  }
  let page = Math.min(pages - 1, state.orbitPage || 0);
  if (page < 0) page = 0;
  let frame, geometry, progress = startMode;

  function pageRows() {
    const slice = all.slice(page * 8, page * 8 + 8);
    rows.innerHTML = slice.map(task => {
      const date = value => loc.format(Date.parse(value));
      const range = task.start && task.due && task.start !== task.due ? date(task.start) + ' – ' + date(task.due) :
        task.due ? date(task.due) : task.start ? 'С ' + date(task.start) : 'Без срока';
      const label = esc([task.id, task.title, statuses[task.status], range].join(' · '));
      return `<button data-task="${task.id}" title="${label}" aria-label="${label}">
        <span class="nb-clip">${esc(task.title)}</span>
        <small><b class="nb-clip">${task.id}</b>${range}</small></button>`;
    }).join('');
    if (!slice.length) rows.textContent = 'Задач пока нет.';
    if (nav) {
      nav.querySelector('small').textContent = (page * 8 + 1) + '–' + (page * 8 + slice.length) + ' из ' + all.length;
      nav.querySelector('[data-step="-1"]').disabled = !page;
      nav.querySelector('[data-step="1"]').disabled = page === pages - 1;
    }
  }

  function layout() {
    const box = stage.getBoundingClientRect(), circle = dial.getBoundingClientRect();
    if (!box.width) return;
    const cx = circle.left - box.left + circle.width / 2;
    const cy = circle.top - box.top + circle.height / 2;
    const radius = circle.width * .402;
    // Позиции дат и график используют одни координаты и при масштабировании страницы.
    const scale = box.width / stage.offsetWidth;
    plot.setAttribute('viewBox', `0 0 ${box.width} ${box.height}`);
    const left = Math.min(246 * scale, Math.max(155 * scale, box.width * .43));
    const right = box.width - 26 * scale;
    rows.style.setProperty('--label', 100 * (left - 18 * scale) / box.width + '%');
    const dateX = value => min === max ? (left + right) / 2 : left + (value - min) / (max - min) * (right - left);
    const intervals = !dated.length ? -1 : Math.min((max - min) / day, Math.max(1, Math.floor((right - left) / (68 * scale))));
    const axis = query('.orbit-axis');
    axis.replaceChildren();
    for (let i = 0; i <= intervals; i++) {
      const value = intervals ? min + Math.round(i * (max - min) / intervals / day) * day : min;
      const mark = document.createElement('span');
      mark.style.left = 100 * dateX(value) / box.width + '%';
      mark.textContent = loc.format(value);
      axis.append(mark);
    }
    let marks = '';
    for (let j = 0; j < 96; j++) {
      const angle = j * Math.PI / 48;
      const point = r => [cx + Math.cos(angle) * r, cy + Math.sin(angle) * r].join(' ');
      marks += 'M' + point(radius + 10 * scale) + 'L' + point(radius + (j % 8 ? 14 : 19) * scale);
    }
    ticks.setAttribute('d',marks);
    plot.replaceChildren(ticks);
    geometry = [];
    // На больших проектах соседние дуги одного статуса вне текущей восьмёрки сливаются.
    for (let i = 0; i < all.length;) {
      const task = all[i], row = rows.children[i - page * 8];
      const centre = row && row.getBoundingClientRect();
      let after = i + 1;
      if (!row && all.length > 48) {
        while (after !== page * 8 && all[after]?.status === task.status) after++;
      }
      const from = task.start || task.due, until = task.due || task.start;
      const x1 = from ? dateX(Date.parse(from)) : left;
      const x2 = until ? dateX(Date.parse(until)) : left;
      const y = row ? centre.top - box.top + centre.height / 2 : cy;
      const unit = Math.PI * 2 / all.length;
      const angle = (i + after) / 2 * unit;
      const span = (after - i) * unit - Math.min(14 * scale / radius, unit * .32);
      const direction = Math.cos(angle) < 0 ? -1 : 1;
      const steps = Math.max(10, Math.ceil(span * 21));
      const points = Array.from({length:steps + 1}, (_,n) => {
        const f = n / steps, a = angle + direction * (f - .5) * span;
        return [cx + radius * Math.sin(a), cy - radius * Math.cos(a), x1 + f * (x2 - x1 || .01), y];
      });
      geometry.push({node:path(task.status), points, row: row && from, width:Math.min(8, span * radius / scale / 2)});
      i = after;
    }
    paint();
  }

  function paint() {
    const t = progress;
    summary.style.opacity = Math.max(0, 1 - 3*t);
    calendar.style.opacity = Math.max(0, 3*t - 2);
    ticks.style.opacity = .62 * Math.max(0, 1 - 3*t);
    for (const {node, points, row, width} of geometry) {
      const amount = row ? t : 0;
      node.style.opacity = row ? 1 : Math.max(0,1 - t * 3);
      let d = '';
      for (const [x,y,u,v] of points) {
        d += (d ? 'L' : 'M') + (x + amount*(u-x)).toFixed(2) + ' ' + (y + amount*(v-y)).toFixed(2);
      }
      node.setAttribute('d',d);
      node.setAttribute('stroke-width', width + amount*(7-width));
    }
  }
  function change(next, animate) {
    cancelAnimationFrame(frame);
    buttons.forEach((button,i) => button.setAttribute('aria-pressed', i === next));
    summary.inert = !!next;
    calendar.inert = !next;
    if (nav) nav.hidden = !next;
    const start = performance.now(), initial = progress;
    const duration = 530 * Math.sqrt(Math.abs(next - initial));
    if (!animate || !duration || !geometry || document.documentElement.dataset.motion === 'off') {
      progress = next;
      if (geometry) paint();
      return;
    }
    function step(now) {
      if (!root.isConnected) return;
      const t = document.documentElement.dataset.motion === 'off' ? 1 : Math.max(0,Math.min(1,(now-start)/duration));
      progress = initial + (next-initial)*t*t*(3-2*t);
      paint();
      if (t < 1) frame = requestAnimationFrame(step);
    }
    frame = requestAnimationFrame(step);
  }
  buttons.forEach((button,i) => button.onclick = () => {
    state.orbitDates = !!i;
    change(i,true);
    NB.save();
  });
  nav?.querySelectorAll('button').forEach(button => {
    button.onclick = () => {
      page += Number(button.dataset.step);
      state.orbitPage = page;
      NB.save();
      pageRows();
      layout();
      if (button.disabled) nav.querySelector('button:enabled').focus();
    };
  });
  pageRows();
  change(startMode,false);
  const resize = new ResizeObserver(() => {
    if (root.isConnected) layout();
    else resize.disconnect();
  });
  resize.observe(stage);
}
