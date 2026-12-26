(() => {
  const width = 232;
  const height = 132;
  const links = [[7, 5], [7, 3], [5, 6], [3, 6]];

  function startingCards() {
    return [[7, 0, 134], [5, 314, 0], [3, 314, 268], [6, 628, 134]]
      .map(([number, x, y]) => ({ id: 'ЗАП-' + number, x, y }));
  }

  function cardBody(task) {
    const date = task.due && new Date(task.due + 'T12:00:00').toLocaleDateString('ru', { day: 'numeric', month: 'short' });
    return `<button class="canvas-task ${task.status}" data-sheen data-task-id="${NB.esc(task.id)}" title="${NB.esc(task.title)}" aria-description="Перетащите карточку или сдвиньте её стрелками">
      <span>${NB.statusIcon(task.status)}${NB.esc(task.id)}</span>
      <strong>${NB.esc(task.title)}</strong>
      <span>${date ? NB.icon('calendar', 14) + date : ''}${NB.avatar(task.assignee)}</span>
    </button>
    <button class="canvas-remove" aria-label="Убрать ${NB.esc(task.id)} с доски" title="Убрать с доски">${NB.icon('close', 14)}</button>`;
  }

  window.renderBoard = root => {
    const { state, icon, save } = NB;
    const board = state.canvas ??= { cards: startingCards() };
    const cards = board.cards;
    const surface = document.createElement('section');
    surface.className = 'canvas';
    surface.innerHTML = `
      <h1>Доска</h1>
      <div class="canvas-stage">
        <svg aria-hidden="true" width="1" height="1"></svg>
      </div>
      <details class="canvas-add">
        <summary>${icon('plus')} Добавить задачу</summary>
        <section></section>
      </details>
      <div class="canvas-zoom">
        <button aria-label="Уменьшить" title="Уменьшить">${icon('minus')}</button>
        <button aria-label="Масштаб 100%" title="Масштаб 100%"></button>
        <button aria-label="Увеличить" title="Увеличить">${icon('plus')}</button>
        <button aria-label="Показать все карточки" title="Показать все карточки">${icon('expand')}</button>
      </div>`;
    root.append(surface);
    const stage = surface.querySelector('.canvas-stage');
    const paths = stage.querySelector('svg');
    const add = surface.querySelector('details');
    const [out, percent, into, fit] = surface.querySelectorAll('.canvas-zoom button');
    const view = board.view ??= { x: 0, y: 0, scale: 1 };
    const point = card => surface.clientWidth < 620 ? card.compact : card;

    function paint() {
      stage.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
      surface.style.backgroundSize = `${22 * view.scale}px ${22 * view.scale}px`;
      surface.style.backgroundPosition = `${view.x}px ${view.y}px`;
      percent.textContent = Math.round(view.scale * 100) + '%';
      out.disabled = view.scale <= .25;
      into.disabled = view.scale >= 2;
    }

    function center(x, y) {
      view.x = (surface.clientWidth - width * view.scale) / 2 - x * view.scale;
      view.y = (surface.clientHeight - height * view.scale) / 2 - y * view.scale;
      paint();
    }

    function showAll(automatic = false) {
      if (!cards.length) return;
      const left = Math.min(...cards.map(c => point(c).x));
      const right = Math.max(...cards.map(c => point(c).x));
      const top = Math.min(...cards.map(c => point(c).y));
      const bottom = Math.max(...cards.map(c => point(c).y));
      view.scale = Math.max(.25, Math.min(1,
        (surface.clientWidth - 48) / (right - left + width),
        (surface.clientHeight - 136) / (bottom - top + height)));
      if (automatic && surface.clientWidth < 620 && view.scale < .9) {
        view.scale = 1;
        center(point(cards[0]).x, point(cards[0]).y);
        view.y = 72 - point(cards[0]).y;
        paint();
        save();
        return;
      }
      center((left + right) / 2, (top + bottom) / 2);
      save();
    }

    function zoom(scale) {
      const ratio = Math.min(2, Math.max(.25, scale)) / view.scale;
      view.x = (view.x - surface.clientWidth / 2) * ratio + surface.clientWidth / 2;
      view.y = (view.y - surface.clientHeight / 2) * ratio + surface.clientHeight / 2;
      view.scale *= ratio;
      paint();
      save();
    }

    function connect() {
      paths.replaceChildren();
      for (const [a, b] of links) {
        const first = cards.find(c => c.id === 'ЗАП-' + a);
        const last = cards.find(c => c.id === 'ЗАП-' + b);
        if (!first || !last) continue;
        const start = point(first), end = point(last);
        const dx = end.x - start.x, dy = end.y - start.y;
        const horizontal = Math.abs(dx) > width;
        const x1 = start.x + (horizontal ? (dx > 0 ? width : 0) : width / 2);
        const x2 = end.x + (horizontal ? (dx > 0 ? 0 : width) : width / 2);
        const y1 = start.y + (horizontal ? height / 2 : dy > 0 ? height : 0);
        const y2 = end.y + (horizontal ? height / 2 : dy > 0 ? 0 : height);
        const mx = (x1 + x2) / 2, my = (y1 + y2) / 2;
        const route = horizontal ? `C${mx},${y1} ${mx},${y2}` : `C${x1},${my} ${x2},${my}`;
        const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
        path.setAttribute('d', `M${x1},${y1} ${route} ${x2},${y2}`);
        const source = state.tasks.find(t => t.id === first.id);
        path.style.color = `var(--${source.status})`;
        paths.append(path);
      }
    }

    function keepVisible(card) {
      const x = card.x * view.scale + view.x;
      const y = card.y * view.scale + view.y;
      if (x < 0 || y < 58 || x + width * view.scale > surface.clientWidth ||
          y + height * view.scale > surface.clientHeight - 58) center(card.x, card.y);
    }

    function attach(card) {
      const task = state.tasks.find(t => t.id === card.id);
      if (!task) return;
      if (!card.compact) {
        let y = 0;
        while (cards.some(c => c.compact && Math.abs(c.compact.y - y) < height + 12)) y += 172;
        card.compact = { x: 0, y };
      }
      const node = document.createElement('div');
      node.className = 'canvas-card';
      node.innerHTML = cardBody(task);
      const move = (x, y) => {
        point(card).x = x;
        point(card).y = y;
        node.style.transform = `translate(${x}px, ${y}px)`;
      };
      move(point(card).x, point(card).y);
      stage.append(node);
      const [open, remove] = node.children;
      open.onclick = () => NB.openTask(task.id);
      node.onfocusin = event => {
        if (event.target.matches(':focus-visible')) keepVisible(point(card));
      };
      open.onkeydown = event => {
        const delta = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
        if (!delta) return;
        event.preventDefault();
        move(point(card).x + delta[0] * 16, point(card).y + delta[1] * 16);
        keepVisible(point(card));
        connect();
        save(true);
      };
      remove.onclick = () => {
        cards.splice(cards.indexOf(card), 1);
        node.remove();
        connect();
        updateMenu();
        add.querySelector('summary').focus();
        save(true);
      };
      draggable(open, (dx, dy) => {
        move(point(card).x + dx / view.scale, point(card).y + dy / view.scale);
        connect();
      });
    }

    function draggable(control, change) {
      control.onpointerdown = event => {
        if (event.button || (control === surface && event.target !== surface)) return;
        const id = event.pointerId;
        control.setPointerCapture(id);
        let x = event.clientX, y = event.clientY, moved = false;
        control.onpointermove = e => {
          if (e.pointerId !== id) return;
          const dx = e.clientX - x, dy = e.clientY - y;
          if (!moved && Math.hypot(dx, dy) < 4) return;
          if (!moved && control !== surface) control.classList.add('dragging');
          moved = true;
          change(dx, dy);
          x = e.clientX;
          y = e.clientY;
        };
        control.onlostpointercapture = () => {
          control.onpointermove = null;
          if (moved) {
            const suppress = e => e.stopImmediatePropagation();
            control.addEventListener('click', suppress, { capture: true, once: true });
            setTimeout(() => control.removeEventListener('click', suppress, true), 0);
            control.classList.remove('dragging');
            save(control !== surface);
          }
        };
      };
    }

    function updateMenu() {
      const list = add.querySelector('section');
      list.replaceChildren();
      for (const task of state.tasks.filter(t => !cards.some(c => c.id === t.id))) {
        const entry = document.createElement('button');
        entry.innerHTML = `${NB.statusIcon(task.status)} <span>${NB.esc(task.id)}</span> ${NB.esc(task.title)}`;
        entry.onclick = () => {
          const card = { id: task.id, x: 0, y: 0 };
          while (cards.some(c => Math.abs(c.x - card.x) < width + 12 && Math.abs(c.y - card.y) < height + 12)) {
            card.y += height + 28;
          }
          cards.push(card);
          attach(card);
          connect();
          updateMenu();
          add.open = false;
          if (view.scale < .75) view.scale = 1;
          keepVisible(point(card));
          stage.lastChild.firstChild.focus();
          save(true);
        };
        list.append(entry);
      }
      if (!list.children.length) list.textContent = 'Все задачи уже на доске.';
      surface.querySelector('.canvas-empty')?.remove();
      if (!cards.length) {
        const empty = document.createElement('button');
        empty.className = 'canvas-empty';
        empty.innerHTML = icon('plus') + 'Добавить первую задачу';
        empty.onclick = () => {
          add.open = true;
          list.firstElementChild.focus();
        };
        surface.append(empty);
      }
    }

    cards.forEach(attach);
    connect();
    updateMenu();
    draggable(surface, (dx, dy) => {
      view.x += dx;
      view.y += dy;
      paint();
    });
    surface.addEventListener('pointerdown', event => {
      if (!add.contains(event.target)) add.open = false;
    });
    add.onkeydown = event => {
      if (event.key === 'Escape') {
        add.open = false;
        add.querySelector('summary').focus();
      }
    };
    out.onclick = () => zoom(view.scale - .15);
    into.onclick = () => zoom(view.scale + .15);
    percent.onclick = () => zoom(1);
    fit.onclick = () => showAll();
    const size = new ResizeObserver(() => {
      if (!surface.isConnected) return size.disconnect();
      if (surface.clientWidth === view.width && surface.clientHeight === view.height) return;
      view.width = surface.clientWidth;
      view.height = surface.clientHeight;
      stage.querySelectorAll('.canvas-card').forEach((node, index) => {
        const { x, y } = point(cards[index]);
        node.style.transform = `translate(${x}px, ${y}px)`;
      });
      connect();
      showAll(true);
    });
    size.observe(surface);
    paint();
  };
})();
