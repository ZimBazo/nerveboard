const assert = require('node:assert/strict');
const {resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const {chromium} = require('playwright');

const file = process.argv[2] || resolve(__dirname, '../index.html');
const url = pathToFileURL(file).href;
const five = '.task-row[data-task="ЗАП-5"]';

async function holdEnter(page, target) {
  await target.focus();
  await page.keyboard.down('Enter');
  await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
}

async function checkTasks(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const back = () => activate('#topbar [data-action=back]');
  const forward = () => activate('#topbar [data-action=forward]');
  const focused = async selector => assert.equal(await page.locator(selector + ':focus').count(), 1, selector);
  async function nav(name) {
    if (narrow) await activate('#topbar [data-action=toggle]');
    await activate(`#tree [data-action=${name}]`);
  }
  await page.goto(url);
  await page.evaluate(() => document.fonts.ready);
  if (!narrow) {
    const viewport = page.viewportSize();
    const tree = page.locator('#tree-list');
    await tree.waitFor({state:'visible'});
    for (const height of [720, 721, 750, 751, 786, 820]) {
      await page.setViewportSize({width:viewport.width, height});
      const overflow = await tree.evaluate(el => el.scrollHeight - el.clientHeight);
      assert.equal(overflow, 0, `Меню демо при высоте ${height} px скрывает ${overflow} px`);
    }
    await page.setViewportSize(viewport);
  }
  await nav('tasks');
  await activate('[data-mode=list]');
  if (narrow) {
    await activate(five);
    await page.keyboard.press('Escape');
    await page.locator('#content').evaluate(el => el.scrollTop = 0);
    await nav('project');
    await back();
    await focused('.task-locator button');
    // Строка «Показать ЗАП-5» ушла за верхнюю границу, а задача ещё ниже экрана.
    await page.locator('.task-toolbar').evaluate(el => el.parentElement.scrollTop = el.offsetTop + 60);
    const row = page.locator('.task-row[data-task="ЗАП-2"]');
    const position = await row.boundingBox();
    for (let i = 0; i < 2; i++) {
      await forward();
      await back();
      await focused('#content');
      assert.equal((await row.boundingBox()).y, position.y);
    }
  }
  await page.selectOption('[data-sort]', 'priority');
  await activate('.task-summary');
  await activate('[data-filter=doing]');
  await activate(five);
  await page.keyboard.press('Escape');
  await nav('mine');
  await activate('[data-mode=roadmap]');
  await page.selectOption('[data-scale]', 'day');
  const map = page.locator('.task-roadmap');
  await map.evaluate(el => el.scrollLeft = 120);
  await back();
  await focused(five);
  assert.equal(await page.locator('.task-row').count(), 2);
  assert.equal(await page.getAttribute('.task-list', 'data-grouping'), 'priority');
  assert.match(await page.innerText('.task-summary'), /В работе/);
  await forward();
  assert.equal(await page.inputValue('[data-scale]'), 'day');
  assert.equal(await map.evaluate(el => el.scrollLeft), 120);
  assert.equal(await page.innerText('.task-overview h1'), 'Мои задачи');
  await back();

  // Фильтры относятся к месту в истории, а данные задачи всегда актуальны.
  await activate('.task-summary');
  await page.selectOption('#task-filter [name=tag]', 'Тексты');
  await page.selectOption('#task-filter [name=owner]', 'Алина Орлова');
  await activate('#task-filter [type=submit]');
  await nav('project');
  assert.ok(await page.isDisabled('#topbar [data-action=forward]'));
  await activate('.studio-tasks-block [data-task="ЗАП-5"]');
  await page.selectOption('#task-sheet [name=status]', 'done');
  await activate('#task-sheet [type=submit]');
  await back();
  await focused('.task-summary');
  assert.equal(await page.locator('.task-row').count(), 0);
  assert.match(await page.innerText('.task-selection'), /Алина Орлова · Тексты/);
  assert.match(await page.innerText('.task-locator'), /ЗАП-5 скрыта фильтром/);
  await activate('[data-clear-filters]');
  assert.equal(await page.locator(five + '.done').count(), 1);
  assert.equal(await page.locator('.task-row').count(), 8);

  if (narrow) {
    const list = page.locator('#content');
    await list.evaluate(el => el.scrollTop = el.scrollHeight);
    await nav('project');
    await back();
    await focused('#content');
    assert.ok(await list.evaluate(el => el.scrollTop + el.clientHeight >= el.scrollHeight - 1));
  }
}

async function checkPages(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const menu = async () => {
    if (narrow) await activate('#topbar [data-action=toggle]');
  };
  const current = page.locator('#tree [data-page=proof][aria-current=page]');
  async function checkCurrent() {
    assert.equal(await current.count(), 1);
    assert.ok(await current.evaluate(button => {
      const tree = button.closest('#tree-list').getBoundingClientRect();
      const row = button.getBoundingClientRect();
      return row.top >= tree.top && row.bottom <= tree.bottom;
    }), 'Строка открытой страницы за краем меню');
  }
  await page.goto(url);
  await page.evaluate(() => {
    const add = (id, title, parent = null) => NB.state.notes.push({id, title, parent, date:'2026-12-29', blocks:[]});
    for (let i = 1; i <= 24; i++) {
      add('shoot' + i, 'Материалы съёмки и согласования № ' + i);
      NB.state.favorites.push('shoot' + i);
    }
    const title = 'Согласование цветопроб для первого разворота и обложки зимнего каталога';
    add('catalog', 'Каталог');
    add('moscow', 'Москва', 'catalog');
    add('kazan', 'Казань', 'catalog');
    add('press1', 'Печать', 'moscow');
    add('press2', 'Печать', 'kazan');
    add('other', title, 'press1');
    add('proof', title, 'press2');
    add('print', title + ' в типографии «Заря»', 'press2');
    NB.state.folded.push('catalog', 'kazan');
    NB.render();
  });
  await menu();
  await activate('#tree [data-action=search]');
  await page.fill('#palette input', 'цветопроб для');
  const hits = page.locator('#results [role=option]');
  assert.equal(await hits.count(), 3);
  assert.match(await hits.nth(0).innerText(), /Москва › Печать/);
  assert.match(await hits.nth(1).innerText(), /Казань › Печать/);
  assert.match(await hits.nth(2).innerText(), /«Заря»/);
  if (narrow) await hits.nth(1).tap();
  else {
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
  }
  await menu();
  await checkCurrent();
  assert.ok(await page.locator('#tree [data-action=search]').evaluate(button =>
    button.getBoundingClientRect().top >= button.closest('nav').getBoundingClientRect().top));
  await activate('#tree [data-fold=catalog]');
  await activate('#tree [data-action=home]');
  await activate('#topbar [data-action=back]');
  await menu();
  await checkCurrent();

  const favorites = '#tree [data-fold=favorites]';
  await activate(favorites);
  assert.equal(await page.getAttribute(favorites, 'aria-expanded'), 'false');
  assert.equal(await page.locator('#tree [data-page=shoot24]').count(), 1);
  await page.reload();
  await menu();
  assert.equal(await page.getAttribute(favorites, 'aria-expanded'), 'false');
  await activate(favorites);
  assert.equal(await page.locator('#tree [data-page=shoot24]').count(), 2);
  await activate('#tree [data-page=shoot24]');
  await menu();
  const selected = page.locator('#tree [data-page=shoot24][aria-current=page]');
  assert.equal(await selected.count(), 2);
  const label = selected.first().locator('[data-title]');
  assert.equal(await label.textContent(), 'Материалы съёмки и согласования № 24');
  assert.ok(await label.evaluate(el => {
    const number = el.querySelector('.nb-numbered > span:last-child');
    return number.textContent === ' № 24' && number.getBoundingClientRect().right <= el.getBoundingClientRect().right + 1;
  }), 'Номер избранной страницы скрыт');
}

async function checkArchive(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const store = async action => {
    await activate('#topbar [popovertarget=page-menu]');
    await activate(`#page-menu [data-action=${action}]`);
    await activate('#topbar [data-action=back]');
  };
  const restore = id => activate(`.library-item [data-id="${id}"][data-to=""]`);
  const row = id => page.locator(`#tree-page-${id}`);
  await page.goto(url);
  await page.evaluate(() => {
    const add = (id, title, parent) => NB.state.notes.push({id, title, parent, blocks:[]});
    add('print', 'Печать', 'decisions');
    add('cover', 'Обложка', 'plan');
    NB.state.favorites.push('decisions');
    NB.go('note', 'plan');
  });
  await store('archivePage');
  assert.equal(await page.getAttribute('#content', 'data-view'), 'archive');
  assert.equal(await page.locator('.library-item').count(), 4);
  assert.equal(await page.locator('#tree [data-page=decisions]').count(), 0);
  await restore('decisions');
  assert.equal(await page.locator('.library-item [data-id=cover][data-to=""]:focus').count(), 1);
  await page.reload();
  assert.equal(await row('plan').count(), 0);
  assert.equal(await row('decisions').count(), 1);
  assert.equal(await row('print').count(), 1);
  assert.equal(await page.locator('#tree [data-page=decisions]').count(), 2);
  assert.equal(await page.locator('.library-item').count(), 2);
  await restore('plan');
  await page.reload();
  assert.equal(await row('cover').count(), 1);
  assert.equal(await page.evaluate(() => NB.state.notes.find(n => n.id === 'decisions').parent), 'plan');

  if (narrow) await activate('#topbar [data-action=toggle]');
  await activate('#tree-page-plan');
  await store('trashPage');
  assert.equal(await page.getAttribute('#content', 'data-view'), 'trash');
  assert.equal(await page.locator('.library-item').count(), 4);
  const child = page.locator('.library-item:has([data-id=decisions])');
  assert.match(await child.innerText(), /План встречи/);
  if (narrow) assert.ok((await child.locator('button').boundingBox()).height >= 44);
  await restore('plan');
  assert.equal(await page.locator('.library-item').count(), 0);
  assert.equal(await row('decisions').count(), 1);
  assert.equal(await row('print').count(), 1);
}

async function checkBoardPages(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const back = () => activate('#topbar [data-action=back]');
  const card = '.canvas .board-note';
  const source = '.board-inspector [data-act=source]';
  const restore = '.library-item [data-type=Notes][data-id=decisions][data-to=""]';
  const locate = async id => {
    await activate('.board-actions [data-act=contents]');
    await activate(`.board-menu [data-link="${id}"]`);
  };
  await page.goto(url);
  await page.evaluate(() => {
    const {state} = NB;
    const {box} = NBBoard;
    state.canvas = {items:[
      box('frame', 0, 0, 300, 240, {id:'frame', text:'Обложка', note:'decisions'}),
      box('sticky', 40, 40, 210, 150, {id:'sticky', text:'Проверить поля', source:'decisions'}),
      box('note', 350, 80, 240, 68, {id:'direct', note:'decisions'})
    ]};
    for (let i = 0; i < 20; i++) {
      state.archivedNotes.push({id:'draft' + i, title:'Выбор макета', blocks:[]});
    }
    NB.go('note', 'plan');
    NBStudio.move('Notes', 'plan', 'archived');
    NB.go('board');
  });
  await page.reload();
  assert.match(await page.locator(card).innerText(), /Выбор макета/);
  assert.match(await page.locator(card).innerText(), /В архиве/);
  if (narrow) await activate(card);
  else await holdEnter(page, page.locator(card));
  assert.equal(await page.getAttribute('#content', 'data-view'), 'archive');
  assert.equal(await page.locator(restore + ':focus').count(), 1);
  const row = await page.locator(restore).boundingBox();
  assert.ok(row.y > 60 && row.y + row.height <= page.viewportSize().height);
  await back();
  assert.equal(await page.locator(card + ':focus').count(), 1);
  await locate('frame');
  assert.equal(await page.locator('.board-inspector [data-act=page]').count(), 0);
  if (!narrow) {
    await page.keyboard.press('Alt+Enter');
    assert.equal(await page.locator(source + ':focus').count(), 1);
  }
  await activate(source);
  await activate('.library-item [data-id=decisions][data-to=trashed]');
  await back();
  assert.match(await page.locator(card).innerText(), /В корзине/);
  await locate('sticky');
  await activate(source);
  assert.equal(await page.getAttribute('#content', 'data-view'), 'trash');
  assert.equal(await page.locator(restore + ':focus').count(), 1);
  await activate(restore);
  await back();
  assert.equal(await page.locator('.board-sticky:focus').count(), 1);
  await activate(source);
  assert.equal(await page.getAttribute('#content', 'data-view'), 'note');
  assert.equal(await page.evaluate(() => NB.state.noteId), 'decisions');
  await back();
  await locate('direct');
  if (narrow) await activate('#topbar [data-action=toggle]');
  await activate('#tree [data-action=home]');
  await back();
  assert.equal(await page.locator(card + ':focus').count(), 1);
  await page.reload();
  await locate('frame');
  await activate(source);
  assert.equal(await page.evaluate(() => NB.state.noteId), 'decisions');
  await back();
  assert.equal(await page.locator(card).innerText(), 'Выбор макета');
  await locate('direct');
  await activate(card);
  assert.equal(await page.getAttribute('#content', 'data-view'), 'note');
  assert.equal(await page.evaluate(() => NB.state.noteId), 'decisions');
}

async function checkBoardTasks(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const back = () => activate('#topbar [data-action=back]');
  const card = '.canvas .board-task[data-task-id="ЗАП-3"]';
  const sticky = '.canvas .board-sticky';
  const linked = '.board-inspector [data-act=linked]';
  const restore = '.library-item [data-type=Tasks][data-id="ЗАП-3"][data-to=""]';
  const counts = () => page.evaluate(() => [NB.state.tasks.length, NB.state.archivedTasks.length, NB.state.trashedTasks.length]);
  await page.goto(url);
  await page.evaluate(() => {
    const {state} = NB;
    const task = state.tasks.find(t => t.id === 'ЗАП-3');
    const sticker = NBBoard.box('sticky', 270, 0, 190, 150, {text:'Согласовать макет', color:'sun'});
    task.origin = {stickerId:sticker.id, text:sticker.text};
    state.canvas = {items:[NBBoard.task(task.id, 0, 0), sticker]};
    // Одинаковые названия и страница с тем же ID не должны перехватить переход.
    state.archivedNotes.push({id:task.id, title:task.title, blocks:[]});
    for (let i = 0; i < 20; i++) state.archivedTasks.push({...task, id:'ЗАП-' + (20 + i), origin:null});
    NB.go('board');
  });
  await activate(card);
  await activate('#task-sheet [data-store=archived]');
  await page.reload();
  for (const [view, label] of [['archive','В архиве'], ['trash','В корзине']]) {
    const text = await page.innerText(card);
    assert.ok(text.includes(label) && text.includes('Подготовить каталог работ'), text);
    const before = await counts();
    await activate(card);
    assert.equal(await page.getAttribute('#content', 'data-view'), view);
    assert.deepEqual(await counts(), before);
    assert.equal(await page.locator(restore + ':focus').count(), 1);
    const row = await page.locator(restore).boundingBox();
    assert.ok(row.y > 60 && row.y + row.height <= page.viewportSize().height);
    assert.match(await page.locator('#library-Tasks-ЗАП-3').innerText(), /ЗАП-3/);
    await back();
    assert.equal(await page.locator(card + ':focus').count(), 1);
    if (narrow) await page.tap(sticky);
    else {
      await page.focus(sticky);
      await page.keyboard.press('Alt+Enter');
      assert.equal(await page.locator(linked + ':focus').count(), 1);
    }
    assert.match(await page.innerText(sticky), /ЗАП-3/);
    assert.ok((await page.getAttribute(sticky, 'aria-label')).includes(label));
    assert.equal(await page.locator('.board-inspector [data-act=convert], .board-inspector [data-act=agent]').count(), 0);
    assert.ok((await page.getAttribute(linked, 'aria-label')).includes(label.toLowerCase()));
    await activate(linked);
    assert.deepEqual(await counts(), before);
    assert.equal(await page.locator(restore + ':focus').count(), 1);
    await activate(view === 'archive' ? '.library-item [data-type=Tasks][data-id="ЗАП-3"][data-to=trashed]' : restore);
    await back();
    assert.equal(await page.locator(sticky + ':focus').count(), 1);
  }
  await activate(linked);
  assert.equal(await page.innerText('#task-sheet h2'), 'ЗАП-3');
  await activate('#task-sheet [data-dismiss]');
  await page.reload();
  await activate(card);
  assert.equal(await page.innerText('#task-sheet h2'), 'ЗАП-3');
  assert.equal(await page.evaluate(() => NB.state.tasks.filter(t => t.id === 'ЗАП-3').length), 1);
}

async function checkNoteTasks(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const back = () => activate('#topbar [data-action=back]');
  const links = page.locator('.doc-content .doc-task[data-task-id="ЗАП-3"]');
  const second = links.nth(1);
  const open = () => narrow ? second.tap() : second.press('Enter');
  const row = '.library-item [data-type=Tasks][data-id="ЗАП-3"]';
  const restore = row + '[data-to=""]';
  const location = () => page.evaluate(() => {
    const {tasks, archivedTasks, trashedTasks} = NB.state;
    return [tasks, archivedTasks, trashedTasks].map(list => list.map(t => t.id));
  });
  const checkReturn = async () => {
    assert.equal(await page.getAttribute('#content', 'data-view'), 'note');
    assert.equal(await page.evaluate(() => NB.state.noteId), 'plan');
    assert.ok(await second.evaluate(link => link === document.activeElement));
    const rect = await second.boundingBox();
    assert.ok(rect.y > 48 && rect.y + rect.height <= page.viewportSize().height);
  };
  await page.goto(url);
  await page.evaluate(() => {
    const {state} = NB;
    const note = state.notes.find(n => n.id === 'plan');
    const task = state.tasks.find(t => t.id === 'ЗАП-3');
    state.archivedNotes.push({id:task.id, title:task.title, blocks:[]});
    for (let i = 0; i < 20; i++) {
      state.archivedTasks.push({...task, id:'ЗАП-' + (20 + i)});
      note.blocks.push({kind:'paragraph', text:'Материалы к встрече ' + i});
    }
    note.blocks.push({kind:'task', id:task.id}, {kind:'task', id:'ЗАП-999'});
    NB.go('note', note.id);
  });
  await page.evaluate(() => document.fonts.ready);
  await open();
  await activate('#task-sheet [data-store=archived]');
  await checkReturn();
  assert.equal(await links.count(), 2);
  assert.match(await second.innerText(), /Подготовить каталог работ/);
  assert.match(await second.innerText(), /В архиве/);
  await activate('.doc-task.missing');
  assert.equal(await page.getAttribute('#content', 'data-view'), 'note');
  for (const view of ['archive', 'trash']) {
    const before = await location();
    if (narrow) await open();
    else await holdEnter(page, second);
    assert.equal(await page.getAttribute('#content', 'data-view'), view);
    assert.deepEqual(await location(), before);
    assert.equal(await page.locator(restore + ':focus').count(), 1);
    await back();
    await checkReturn();
    await activate('#topbar [data-action=forward]');
    assert.equal(await page.locator(restore + ':focus').count(), 1);
    await activate(view === 'archive' ? row + '[data-to=trashed]' : restore);
    await back();
    await checkReturn();
    if (view === 'archive') assert.match(await links.first().innerText(), /В корзине/);
  }
  await open();
  assert.equal(await page.innerText('#task-sheet h2'), 'ЗАП-3');
  await page.fill('#task-sheet [name=title]', 'Сверить каталог');
  await activate('#task-sheet [type=submit]');
  await checkReturn();
  assert.deepEqual(await links.locator('.doc-subject').allTextContents(), ['Сверить каталог', 'Сверить каталог']);
  await page.reload();
  assert.equal(await links.count(), 2);
  await open();
  assert.equal(await page.inputValue('#task-sheet [name=title]'), 'Сверить каталог');
  assert.equal(await page.evaluate(() => NB.state.tasks.filter(t => t.id === 'ЗАП-3').length), 1);
  await page.keyboard.press('Escape');
  await activate(narrow ? '#topbar [data-action=search]' : '#tree [data-action=search]');
  await page.fill('#palette input', 'ЗАП-3');
  await activate('#results [role=option].current');
  await activate('#task-sheet [data-store=trashed]');
  assert.ok(await links.first().evaluate(link => link === document.activeElement));
  assert.match(await second.innerText(), /В корзине/);
}

async function checkInbox(page, narrow) {
  const activate = async (selector, hold = false) => {
    if (narrow) return page.tap(selector);
    return hold ? holdEnter(page, page.locator(selector)) : page.press(selector, 'Enter');
  };
  const back = () => activate('#topbar [data-action=back]');
  const event = i => `.library-item[data-event="${i}"]`;
  const focused = async selector => assert.equal(await page.locator(selector + ':focus').count(), 1, selector);
  const row = '.library-item [data-type=Tasks][data-id="ЗАП-3"]';
  const restore = row + '[data-to=""]';
  const read = () => page.evaluate(() => NB.state.inbox.map(item => item.read));
  await page.goto(url);
  await page.evaluate(() => {
    const {state} = NB;
    state.prefs.events = true;
    state.prefs.sound = false;
    const item = {id:'ЗАП-3', action:'Новый комментарий', read:false, date:Date.now()};
    state.inbox = [{...item}, {...item}];
    state.archivedNotes.push({id:item.id, title:'Подготовить каталог работ', blocks:[]});
    NBStudio.move('Tasks', item.id, 'archived');
    NB.go('inbox');
  });
  for (const [view, label] of [['archive','В архиве'], ['trash','В корзине']]) {
    assert.ok((await page.innerText(event(1))).includes(label));
    await activate(event(1), true);
    assert.equal(await page.getAttribute('#content', 'data-view'), view);
    await focused(restore);
    assert.deepEqual(await read(), [false, true]);
    await back();
    await focused(event(1));
    await activate('#topbar [data-action=forward]');
    await focused(restore);
    await activate(view === 'archive' ? row + '[data-to=trashed]' : restore);
    await back();
    await focused(event(1));
  }
  await activate(event(1));
  assert.equal(await page.innerText('#task-sheet h2'), 'ЗАП-3');
  await page.fill('#task-sheet [name=title]', 'Сверить каталог');
  await activate('#task-sheet [type=submit]');
  await focused(event(2));
  assert.deepEqual(await read(), [false, false, true]);
  await page.reload();
  assert.match(await page.innerText(event(2)), /Сверить каталог/);
  await activate(event(2));
  await activate('#task-sheet [data-store=archived]');
  await focused(event(2));
  assert.match(await page.innerText(event(2)), /В архиве/);
  await activate('[data-read]', true);
  assert.deepEqual(await read(), [true, true, true]);
  assert.equal(await page.getAttribute('#content', 'data-view'), 'inbox');
  await focused(event(0));
}

async function checkAgentLinks(page, narrow) {
  const activate = selector => narrow ? page.tap(selector) : page.press(selector, 'Enter');
  const open = async () => {
    if (narrow) await activate('#topbar [data-action=toggle]');
    await activate('.agent-entry');
  };
  const task = '#agent .agent-ref[data-task-ref="ЗАП-5"]';
  const dependency = '#agent .agent-dependency[data-task-ref="ЗАП-5"]';
  const row = '.library-item [data-type=Tasks][data-id="ЗАП-5"]';
  const restore = row + '[data-to=""]';
  const close = () => activate('#agent [data-agent-close]');
  const follow = selector => narrow ? activate(selector) : holdEnter(page, page.locator(selector));
  const back = async selector => {
    await follow('#topbar [data-action=back]');
    assert.equal(await page.innerText('#agent h2'), 'Составь сводку проекта');
    assert.equal(await page.locator(selector + ':focus').count(), 1);
  };
  await page.goto(url);
  await open();
  await page.fill('#agent-prompt', 'Составь сводку проекта');
  await activate('#agent .agent-compose [type=submit]');
  await page.waitForSelector('#agent [data-repeat]');
  const jobs = () => page.evaluate(() => NB.state.agentJobs);
  const before = await jobs();
  await activate(task);
  await activate('#task-sheet [data-store=archived]');
  await page.reload();
  await open();
  await activate('#agent [data-history]');
  await activate('#agent [data-job]');
  for (const [view, label, link] of [['archive','В архиве',dependency], ['trash','В корзине',task]]) {
    for (const selector of [task, dependency]) assert.ok((await page.innerText(selector)).includes(label));
    await follow(link);
    assert.equal(await page.getAttribute('#content', 'data-view'), view);
    assert.equal(await page.locator(restore + ':focus').count(), 1);
    await back(link);
    if (narrow) await close();
    await activate('#topbar [data-action=forward]');
    assert.ok(await page.isHidden('#agent'));
    assert.equal(await page.locator(restore + ':focus').count(), 1);
    await activate(view === 'archive' ? row + '[data-to=trashed]' : restore);
    await back(link);
  }
  assert.doesNotMatch(await page.innerText(task), /В архиве|В корзине/);
  const title = '#task-sheet [name=title]';
  const returned = async selector => {
    await page.waitForSelector(selector + ':focus', {timeout:3000});
    assert.equal(await page.innerText('#agent h2'), 'Составь сводку проекта');
    assert.equal(await page.inputValue('#agent-prompt'), 'Покажи сроки');
    assert.ok(await page.isHidden('#task-sheet'));
    assert.deepEqual(await jobs(), before);
  };
  await page.fill('#agent-prompt', 'Покажи сроки');
  const report = await page.innerText(task);
  await activate(dependency);
  assert.equal(await page.innerText('#task-sheet h2'), 'ЗАП-5');
  await page.fill(title, 'Уточнить подписи к фотографиям');
  await follow('#task-sheet [type=submit]');
  await returned(dependency);
  assert.equal(await page.innerText(task), report);
  await activate(task);
  assert.equal(await page.inputValue(title), 'Уточнить подписи к фотографиям');
  await page.fill(title, 'Не сохранять');
  if (narrow) await activate('#task-sheet footer [data-dismiss]');
  else {
    await page.keyboard.down('Escape');
    await page.waitForSelector(task + ':focus', {timeout:3000});
    await page.keyboard.down('Escape');
    await page.keyboard.up('Escape');
  }
  await returned(task);
  await activate(dependency);
  assert.equal(await page.inputValue(title), 'Уточнить подписи к фотографиям');
  await activate('#task-sheet header [data-dismiss]');
  await returned(dependency);
  assert.equal(await page.evaluate(() => NB.state.tasks.filter(t => t.id === 'ЗАП-5').length), 1);
}

(async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROMIUM_PATH});
  try {
    for (const check of [checkTasks, checkPages, checkArchive, checkBoardPages, checkBoardTasks, checkNoteTasks, checkInbox, checkAgentLinks]) for (const narrow of [false, true]) {
      const context = await browser.newContext({
        viewport:narrow ? {width:320, height:680} : {width:1280, height:820},
        hasTouch:narrow, reducedMotion:'reduce', offline:true
      });
      const page = await context.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
      await check(page, narrow);
      assert.deepEqual(errors, []);
      console.log('PASS', check.name, narrow ? '320 px, касания' : '1280 px, клавиатура', file);
      await context.close();
    }
  } finally {
    await browser.close();
  }
})();
