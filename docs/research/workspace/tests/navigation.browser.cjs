const assert = require('node:assert/strict');
const {resolve} = require('node:path');
const {pathToFileURL} = require('node:url');
const {chromium} = require('playwright');

const file = process.argv[2] || resolve(__dirname, '../index.html');
const url = pathToFileURL(file).href;
const five = '.task-row[data-task="ЗАП-5"]';

async function check(page, narrow) {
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
    const tree = page.locator('#tree');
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

(async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROMIUM_PATH});
  try {
    for (const narrow of [false, true]) {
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
      console.log('PASS', narrow ? '320 px, касания' : '1280 px, клавиатура', file);
      await context.close();
    }
  } finally {
    await browser.close();
  }
})();
