const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {test} = require('node:test');
const vm = require('node:vm');

// Загружаем те же правила и демонстрационные задачи, что и в index.html.
const page = vm.createContext({
  document:{getElementById:() => ({})}, structuredClone, crypto, TextEncoder, btoa
});
page.window = page;
for (const name of ['tasks.js','agent-rules.js']) {
  vm.runInContext(readFileSync(join(__dirname,'..',name),'utf8'), page, {filename:name});
}
const rules = page.NBAgentRules;
const people = ['Алина Орлова','Борис Соколов'];
const project = {project:true, notes:[], taskId:''};
const friday = '2027-01-01';
const today = new Date(2026,11,28,23,55);
const ask = (text, scope = project, date = today) => rules.suggest(text,rules.collect(scope),date);

test.beforeEach(() => {
  page.NB = {state:{people, tasks:page.NBTasks.seed(people), notes:[], project:'Запуск каталога'}};
});

test('Ближайший день недели включает сегодня и учитывает переход через Новый год', () => {
  const days = ['понедельник','вторник','среду','четверг','пятницу','субботу','воскресенье'];
  const dates = ['2026-12-28','2026-12-29','2026-12-30','2026-12-31',friday,'2027-01-02','2027-01-03',
    '2027-01-04','2027-01-05','2027-01-06','2027-01-07','2027-01-08','2027-01-09'];
  for (const [start,day] of days.entries()) {
    const when = new Date(2026,11,28 + start,23,55);
    for (const [target,name] of days.entries()) {
      const result = ask('Перенеси на ' + name, project, when);
      assert.equal(result.clarify.value, dates[target < start ? target + 7 : target], day + ' → ' + name);
    }
  }
});

test('При нескольких вариантах или неверной дате помощник спрашивает, что выбрать', () => {
  for (const [prompt,field] of [
    ['Переведи ЗАП-5 в Готово или Бэклог','status'],
    ['Переведи ЗАП-5 в работу или в Готово','status'],
    ['Назначь ЗАП-5 на меня или Бориса','assignee'],
    ['Назначь ЗАП-5 Борису или Ивану','assignee'],
    ['Поставь ЗАП-5 на 31 февраля 2027','due'],
    ['Перенеси ЗАП-5 на среду или пятницу','due']
  ]) {
    const result = ask(prompt);
    assert.equal(result.changes.length,0,prompt);
    assert.equal(result.clarify.field,field,prompt);
    assert.equal(result.clarify.value,null,prompt);
  }
});

test('Ответ ограничен указанными задачами, источниками и датой начала', () => {
  const scope = {project:false, notes:[], taskId:'ЗАП-5'};
  const prompt = 'Перенеси ЗАП-4 или ЗАП-5 на пятницу';
  const {clarify} = ask(prompt);
  assert.deepEqual([...clarify.ids],['ЗАП-4','ЗАП-5']);
  assert.equal(ask(prompt,scope).clarify,undefined);
  assert.equal(ask('Перенеси на пятницу',scope).changes[0].due,friday);
  const outside = rules.resolve(clarify,rules.collect(scope),'ЗАП-4',friday);
  assert.equal(outside.changes.length,0);
  for (const [id,due] of [['ЗАП-1',friday],['ЗАП-4','2026-12-28'],['ЗАП-5','2027-02-29']]) {
    assert.equal(rules.resolve(clarify,rules.collect(project),id,due).changes.length,0);
  }
});

test('Проверка сохраняет оба изменения в предложении и замечает последующую правку задачи', async () => {
  const {tasks} = page.NB.state;
  const before = structuredClone(tasks);
  const {clarify} = ask('Переведи в Готово и перенеси срок на пятницу');
  const contents = rules.collect(project);
  const result = rules.resolve(clarify,contents,'ЗАП-5','2027-01-08');
  const {changes} = rules.prepare(result,tasks);
  assert.equal(changes[0].due,'2027-01-08');
  assert.equal(changes[0].status,'done');
  const snapshot = await rules.snapshot(contents,changes);
  assert.equal(await rules.verify(project,null,changes,snapshot),true);
  assert.deepEqual(structuredClone(tasks),before);
  tasks.find(t => t.id === 'ЗАП-5').title = 'Проверить подписи';
  assert.equal(await rules.verify(project,null,changes,snapshot),false);
});
