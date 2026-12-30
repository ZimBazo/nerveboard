(() => {
  const content = document.getElementById('content');
  const sheet = document.getElementById('task-sheet');
  const cards = '.task-row, .doc-task, .canvas .board-task, .studio-task, .orbit-rows [data-task]';

  function related(task) {
    const { tasks, notes } = NB.state;
    const links = [];
    for (const other of tasks) {
      const relation = task.parent === other.id ? 'Родительская задача' :
        other.parent === task.id ? 'Подзадача' :
        task.depends.includes(other.id) ? 'Зависит от' :
        other.depends.includes(task.id) ? 'Зависимая задача' : '';
      if (relation) links.push({
        icon: NB.statusIcon(other.status), label: relation + ' · ' + other.id,
        title: other.title, open: () => NB.openTask(other.id)
      });
    }
    for (const note of notes) {
      if (!note.blocks.some(b => b.kind === 'task' && b.id === task.id)) continue;
      links.push({
        icon: NB.icon('file'), label: 'На странице', title: note.title || 'Без названия',
        open() {
          NB.go('note', note.id);
          const link = content.querySelector(`.doc-task[data-task-id="${task.id}"]`);
          link?.scrollIntoView({ block: 'center' });
          link?.focus({ preventScroll: true });
        }
      });
    }
    const board = NBBoard.data().items.find(item => item.task === task.id);
    if (board) links.push({
      icon: NB.icon('board'), label: 'На доске', title: NB.state.project,
      open: () => NBBoard.show(board.id)
    });
    return links;
  }

  function show(task, anchor, held = false) {
    const links = related(task);
    const dialog = document.createElement('dialog');
    dialog.id = 'task-focus';
    dialog.setAttribute('aria-label', 'Связи задачи ' + task.id);
    dialog.innerHTML = `
      ${NB.action('close', 'Закрыть связи', 'data-dismiss')}
      <div class="focus-map ${task.status}">
        <svg class="focus-wires" aria-hidden="true"></svg>
        <button class="focus-current" autofocus>
          <span>${NB.statusIcon(task.status)}${task.id}</span>
          <strong title="${NB.esc(task.title)}">${NB.esc(task.title)}</strong>
        </button>
        <div class="focus-links">
          ${links.map(link => `<button>
            <span>${link.icon}${NB.esc(link.label)}</span>
            <strong title="${NB.esc(link.title)}">${NB.esc(link.title)}</strong>
          </button>`).join('') || '<p>У этой задачи пока нет связей</p>'}
        </div>
      </div>`;
    const map = dialog.querySelector('.focus-map');
    const current = map.querySelector('.focus-current');
    const nodes = [...map.querySelectorAll('.focus-links button')];
    const wires = map.querySelector('.focus-wires');
    const from = anchor?.getBoundingClientRect();
    const compact = matchMedia('(max-width: 680px)');

    function layout() {
      const narrow = compact.matches || links.length > 7 || dialog.clientHeight < 500;
      const right = !narrow && from && from.left + from.width / 2 > innerWidth / 2;
      map.classList.toggle('stacked', narrow);
      map.classList.toggle('mirrored', !!right);
      const left = from && !narrow ? from.left + from.width / 2 - current.offsetWidth / 2 - current.offsetLeft :
        (dialog.clientWidth - map.offsetWidth) / 2;
      const top = from && !narrow ? from.top + from.height / 2 - map.offsetHeight / 2 :
        (dialog.clientHeight - map.offsetHeight) / 2;
      map.style.left = Math.max(16, Math.min(left, dialog.clientWidth - map.offsetWidth - 16)) + 'px';
      map.style.top = Math.max(52, Math.min(top, dialog.clientHeight - map.offsetHeight - 20)) + 'px';
      const origin = map.getBoundingClientRect();
      const start = current.getBoundingClientRect();
      const x = (right || narrow ? start.left : start.right) - origin.left;
      const y = start.top + start.height / 2 - origin.top;
      wires.innerHTML = nodes.map(node => {
        const target = node.getBoundingClientRect();
        const a = (right ? target.right : target.left) - origin.left;
        const b = target.top + target.height / 2 - origin.top;
        const mid = (x + a) / 2;
        const path = narrow ? `M${x} ${y} q-16 0 -16 16 V${b-16} q0 16 16 16` :
          `M${x} ${y} C${mid} ${y} ${mid} ${b} ${a} ${b}`;
        return `<path d="${path}"/><path class="focus-pulse" pathLength="100" d="${path}"/>`;
      }).join('');
    }

    const events = new AbortController();
    const resize = new ResizeObserver(layout);
    function close() {
      events.abort();
      resize.disconnect();
      dialog.close();
      dialog.remove();
    }
    dialog.oncancel = close;
    dialog.onclick = event => {
      const button = event.target.closest('button');
      if (!button || button.hasAttribute('data-dismiss')) return close();
      close();
      if (sheet.open) {
        if (button === current) return;
        sheet.close('navigate');
      }
      if (button === current) NB.openTask(task.id);
      else links[nodes.indexOf(button)].open();
    };
    if (held) {
      window.addEventListener('keyup', e => {
        if (e.code === 'KeyG') close();
      }, { signal: events.signal });
      window.addEventListener('blur', close, { signal: events.signal });
    }
    document.body.append(dialog);
    dialog.showModal();
    resize.observe(dialog);
    resize.observe(map);
    layout();
    dialog.scrollTop = 0;
  }

  function reveal(node, event, held) {
    if (!node || node.closest('[inert]') || document.querySelector('dialog[open], :popover-open, .dragging, .rescheduling, .canvas.moving')) return;
    const task = NB.state.tasks.find(t => t.id === (node.dataset.task || node.dataset.taskId));
    if (!task) return;
    event.preventDefault();
    show(task, node, held);
  }
  content.addEventListener('contextmenu', event => reveal(event.target.closest(cards), event, false));
  document.addEventListener('keydown', event => {
    if (event.code !== 'KeyG' || event.repeat || event.defaultPrevented || event.isComposing ||
        event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !NB.state.prefs.shortcuts ||
        !content.isConnected || event.target.isContentEditable || event.target.closest('input, textarea, select, dialog')) return;
    const focused = event.target.closest(cards);
    const hovered = content.querySelector(`:is(${cards}):hover`);
    reveal(hovered || focused, event, true);
  });
  window.NBFocus = { show, related };
})();
