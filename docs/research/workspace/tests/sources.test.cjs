const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {test} = require('node:test');
const vm = require('node:vm');

function workspace() {
  const tasks = [1,2,3].map(n => ({
    id:'ЗАП-' + n, title:'Задача ' + n, status:'todo', depends:[], due:'', start:'', assignee:''
  }));
  const note = {id:'plan', title:'План', blocks:[
    {kind:'check',text:'Сверить подписи'}, {kind:'check',text:'Запросить смету'}
  ]};
  const state = {tasks, notes:[note], project:'Каталог', prefs:{}, people:[]};
  const page = {window:{}, NB:{state,plainText:text => text}, NBTasks:{labels:{todo:'К выполнению'}},
    crypto, TextEncoder, btoa};
  vm.runInNewContext(readFileSync(join(__dirname,'..','agent-rules.js'),'utf8'),page);
  return {rules:page.window.NBAgentRules, note, notes:state.notes, tasks};
}

test('Только выбранные задачи доступны для сводки, уточнения и правки', () => {
  const {rules,tasks} = workspace();
  const scope = {notes:[],taskIds:['ЗАП-1','ЗАП-3']};
  const input = rules.collect(scope);
  assert.deepEqual(Array.from(input.tasks,t => t.id),scope.taskIds);
  assert.deepEqual([...rules.suggest('Перенеси на пятницу',input).clarify.ids],scope.taskIds);
  assert.equal(rules.suggest('Перенеси ЗАП-2 на завтра',input).changes.length,0);
  tasks.pop();
  assert.equal(rules.collect(scope),undefined);
});

test('Зависимость вне выбора видна по номеру без ссылки, названия и статуса', () => {
  const {rules,tasks} = workspace();
  tasks[0].depends = ['ЗАП-2','ЗАП-3'];
  const input = rules.collect({notes:[],taskIds:['ЗАП-1','ЗАП-3']});
  const result = rules.suggest('Что мешает ЗАП-1?',input);
  assert.match(result.lines[0].reason,/ЗАП-2/);
  assert.doesNotMatch(JSON.stringify(result),/Задача 2/);
  assert.deepEqual(Array.from(result.lines[0].links,link => link.id),['ЗАП-3']);
});

test('Подтверждение правки проверяет выбранную задачу и границы поручения', async () => {
  const {rules,tasks} = workspace();
  const scope = {notes:[],taskIds:['ЗАП-1','ЗАП-3']};
  const input = rules.collect(scope);
  const {clarify} = rules.suggest('Перенеси на пятницу',input);
  const resolve = id => rules.resolve(clarify,input,id,'2027-01-08');
  assert.equal(resolve('ЗАП-2').changes.length,0);
  const {changes} = rules.prepare(resolve('ЗАП-1'),tasks);
  const saved = await rules.snapshot(input,changes);
  const verify = context => rules.verify(context,null,changes,saved);
  assert.equal(await verify({notes:[],taskIds:['ЗАП-2','ЗАП-3']}),false);
  tasks[1].title = 'За пределами выбора';
  assert.equal(await verify(scope),true);
  tasks[0].title = 'Новая версия задачи';
  assert.equal(await verify(scope),false);
});

test('У каждой страницы свой выбор, даже когда номера блоков совпадают', () => {
  const {rules,note,notes} = workspace();
  notes.push({...structuredClone(note),id:'next'},{...structuredClone(note),id:'whole'});
  const scope = {notes:['plan','next','whole'],excerpts:[
    {id:'plan',index:1,text:'Запросить смету'},
    {id:'next',index:0,text:'Сверить подписи'}
  ]};
  const indexes = () => Array.from(rules.collect(scope).blocks,b => [b.id,b.index]);
  assert.deepEqual(indexes(),[['plan',1],['next',0],['whole',0],['whole',1]]);
  note.blocks.pop();
  assert.equal(rules.collect(scope),undefined);
});

test('В разборе остаётся только выбранный блок с исходным номером', async () => {
  const {rules,note} = workspace();
  const scope = {notes:['plan'], excerpts:[{id:'plan',index:1,text:'Запросить смету'}]};
  const input = rules.collect(scope);
  assert.deepEqual(Array.from(input.blocks,b => b.index),[1]);
  const {changes} = rules.prepare(rules.suggest('Разбери встречу',input),[]);
  assert.equal(changes.length,1);
  assert.equal(changes[0].source.text,'Запросить смету');
  const saved = await rules.snapshot(input,changes);
  note.blocks[0].text = 'Поменялся другой блок';
  assert.equal(await rules.verify(scope,null,changes,saved),true);
  note.blocks.unshift({kind:'paragraph',text:'Новый абзац'});
  assert.equal(rules.collect(scope),undefined);
  assert.equal(await rules.verify(scope,null,changes,saved),false);
});
