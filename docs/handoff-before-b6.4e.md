# Nervboard · передача контекста на 23 декабря 2026 года

**B6.3b3 archive/task-cycle/recovery завершён только code/pure/docs. Следующий отдельный срез — B6.4e actual archive/recovery acceptance на own fresh PG18/new profiles, не B7.** B6.4d marker fix/actual link/create/assignee **3/3 PASS**, FIX B6.4b/два unpaced burst probes/first-run/smoke/duo PASS и исторические failures сохранены. Это рабочее дерево `nerveboard_2` поверх `327fe7e`, не clean revision/release. Исходный проект, все прежние изменения и evidence сохранены; production/core helpers/vendor/research не менялись. Коммитов/публикаций/делегирования нет. **B8 in-flight creation restart unresolved; B6/B9/этап 1 не закрыты.**

## B6.3b3 — archive/task-cycle/recovery code/pure

- Scope: только `scripts/native-{archive,task-cycle,recovery}.py`, новый `scripts/tests/test_native_archive_recovery.py` и **6** directly stale docs. Готовые `native_identity`, smoke/duo/window и `native_task_observation` не переписаны/не ослаблены. Все starts/restarts — checked pin из fresh run, own screens/per-client profiles, explicit текущий server (peer recovery — прежний proxy), no product/default/shared/Keychain fallback.
- Archive: BlockSurface `p`/U+FFFC/UUID, exact note bytes/revision через rename/archive, task version/ID и board object; viewer/archived native no-write, cached link после membership revoke обязан отказать. Selector с проверенным UUID фиксируется **до** отзыва, healthy reader после ожидаемой socket-ошибки не переиспользуется. Owner restart открывает тот же архив с пустой историей. Task-cycle: note/board→conflict→explicit rebase→assignee/status/dates, Kanban/roadmap/оба restarts, note snapshot/board reference не меняются.
- Recovery main **сознательно ограничен** native offline→две адресные peer edits→reconnect/personal undo/redo→acknowledged process restart. One unpaced type, revisions по scalar callbacks; transport error при offline/ready — ожидаемый production status, held/stopped/UI refusal — не retry. После quit/reap — отдельный readonly scoped SQLite reader с BLOB UUID/FIFO/original bytes/snapshot/draft/rejected flags; immutable только без nonempty WAL. Нет file archive/retire/авто resume/retry/raw Yjs updates/model setter.
- Held/durable draft и большой undo — **pure/mock witnesses, не native PASS**. Отдельный readonly held-reader не трогает healthy gate; UI memory draft не объявляется durable. Exact rejected+dependent/independent opaque tail сохраняется целиком; reader не доказывает валидность/зависимости пакетов. Prepared `oversized_undo` (не вызывается main) требует будущую validated Rust v1 server fixture: refusal до изменения document/selection/pending/server, после reset только UI-warning доступность обеих history branches прежняя; oversized live restore — failure. Production обоих лимитов/history_trial не менялась и Rust здесь не запускался.
- Проверки: Python **81/81 PASS** (55 прежних + **26** новых targeted pure/mock), AST **24** files, diff-check и **331** local docs links/anchors. Scope baseline **364** files: **9** ожидаемых modified + **1** новый test file, **355** прежних unchanged (включая прежние удаления), новых удалений нет. Финальные команды/логи/scope — `target/verification/b6.3b3-440fc5b7a0d9/`. **GUI/PG/HTTP/API/cargo builds/Keychain не запускались**; SQLite только новые синтетические unit fixtures. Последний disk observation остаётся B6.4d (~29 GiB), нового замера/очистки не было; caches/profiles/PG/evidence не удалялись.

**Next B6.4e:** отдельно согласовать runtime, прочитать этот scope и [testing](testing.md#archivetask-cyclerecovery-b63b3), затем только actual archive/task-cycle/ограниченный recovery через entrypoints на **новом own PG18 `_test` cluster/unique schemas/free loopback ports/new profiles**. Перед каждым build ≥3 GiB; current checked isolated test artifact, bounded own cleanup/reap/stop и независимая проверка, все failures/proof/screens сохранить. Не запускать полный accept-macos/Keychain/Launch Services/OS dialogs/external API или исходный проект. Нет нового разрешения runtime в B6.3b3.

**Scenario gaps:** validated v1 large server-fixture helper ещё отсутствует; native server-rejected held-tail/durable draft/restart и pending/ACK-loss process restart main не принимает. Explicit held resolution/discard/retry отсутствует в публичном UI — отдельная implementation need, не оправдание auto-resume или legacy runtime. Settings/server-switch/mods/NervBot, rich B7/B8 и OS IME/VoiceOver/полный acceptance — позднее.

## B6.4d — bounded task-marker hit-testing

### Причина и исправление

- До production fix добавлена persistent-host regression: nearest-caret `index_at` возвращает marker offset для blank space, а `mouse_down` ошибочно эмитит `OpenIssue`. GPUI test font даёт U+FFFC 9.6 px и скрывает исходный случай. Сначала failing zero-advance geometry fixture (`regression-failing-before.log`), затем **настоящий headless AppleTextSystem** подтвердил **0 px** и тот же FAIL при восстановленных исходных ветках hit-test/layout (`native-real-failing-before.log`, exit 101). App/GUI/Keychain в headless regression не запускаются; новый macOS dev-dependency уже был в lock graph.
- `surface.rs`: caret отдельно от `task_at`. Пустое место справа/ниже/caption/другие строки — только focus/caret/select. OpenIssue — release внутри того же marker после single unmodified press, без существующего выделения или drag >3 px. Shift/drag/selection-collapse не открывают задачу; изменение projection сбрасывает candidate, UI draft не активирует marker.
- `paint.rs`: исходный U+FFFC получает **28×26 px** видимый marker с иконкой, рамкой и доступным именем «Открыть задачу <UUID>». Advance/wrapping/caret/selection/hitbox согласованы; soft-wrap boundary получает downstream geometry, не пустой хвост предыдущей строки. Документ/projection/native UTF-16 не конвертируются: task **1 unit**. Кнопка с названием открывает тот же canonical UUID. Это не rich chip B7/VoiceOver acceptance.
- Один document/history/LiveNote/scope, strict stale/anchors/ACK-safe burst и очередь не менялись. Read-only select/copy/open и direct callbacks no-write сохранены. Два новых host tests: task-only regression и matrix task-only/mixed Unicode/wrapped+literal newline × owner/viewer, far/near/outside/blank, Shift/drag/selection intention, native text/caret API, exact marker/button UUID и zero Push.
- Ранние headless failures сохранены: `regressions-after-{1,2,3}.log` — overflow в layout, затем два geometry/selection assertions. Итоговый `regressions-after-4.log` — **2/2 PASS** до полных desktop-прогонов; ранние логи не выдаются за зелёную проверку.

### Проверки и actual runtime

- Fmt PASS; desktop **59 passed** с `native-tests` и **59 passed** с `native-tests,isolated-test-identity` (57 прежних + 2 новых). Live/sync/outbox **212 / 5 ignored**; workspace без desktop **279 / 22 ignored** (live 46, sync 152 / 5 ignored, outbox 14). Strict workspace/all-targets Clippy обоих feature-наборов `-D warnings`, product check, current server build и test-only `.app` package PASS. Rust offline/locked; точные команды/логи — `target/verification/b6.4d/checks.json`. Прежний linker warning `__eh_frame` сохранён.
- На build gates `df`: **33 → 29 GiB available**; более поздний `artifact-evidence.json` сохранил **29 735 211 008 bytes** (около **27.7 GiB**), не новое измерение docs-followup. Порог ≥3 GiB проверяется перед каждой build-командой. Удалений/очисток нет. Pinned test binary SHA-256 **`70c370928398b71d6302c85cc565324330046686bf2724d79b335d21d64244ee`**, plist/identity/ad hoc signature и readonly per-run pin/manifest checked. Product `.app` не собирался/не запускался.
- Первый actual `f99925aeff61` (03:11:36–03:11:58 +03): reader blank click/type/Enter/undo уже PASS/no-write; дальше **harness selector FAIL**, link **19.620 s**. `note-task-0 within=editor` неверен: кнопки — siblings scroll `editor` (host source/screenshot). Только `native_task_observation.task_selector` исправлен на `role:button id:note-task-N` с прежним exact UUID/order guard; добавлен pure sibling-layout regression. Исходный pointer input, assertions/timeouts/retries/pacing и три task scripts не менялись. Python **55 passed** (54 прежних + 1). Failure evidence сохранено, не production workaround.
- Повтор — **новый** `f4748e5e0f73`, 03:26:53–03:27:45 +03, trusted extracted PG18.7, fresh UUID cluster/DB, уникальная schema/server на сценарий, новые profiles/pins, direct hidden controllable windows. `run-native.py` переиспользует reviewed B6.4c allocator/observation (prefix n64c/b64c сохранён, clusters не переиспользуются); bounded groups/finally stop. Без Launch Services/Keychain/OS dialogs/external APIs/global services/реальных данных/full acceptance.

| Сценарий | Actual | Native run (`target/native-runs/`) | Screens |
| --- | --- | --- | --- |
| link | **PASS 20.420 s** | `0b994c065044485eaca58e7b47b85585` | 12 |
| create | **PASS 19.632 s** | `ed391466bcc64efda27366029f959deb` | 8 |
| assignee | **PASS 10.086 s** | `275e3008de6345309a8faf2ded6dd295` | 4 |

Время — elapsed runner, не benchmark. Реально пройдены canonical picker/note/button/card/board UUID среди decoys, exact acknowledged state, reader native no-write, role promotion/demotion/revocation, task save/reopen, lost response→same request ID/body→один issue/embed, stale source не восстановлен/новая вставка явно, undo embed оставляет issue, completed-operation process restart/empty history, assignee в card/Kanban/roadmap/restart с сохранением других полей. **In-flight creation restart B8 не проверен и unresolved.**

### Evidence и cleanup

`target/verification/b6.4d/{artifact-evidence.json,checks.json,native-real-failing-before.log}`, `<verification>/{summary.json,isolation-before.log,isolation-after.log}`, per-scenario events/proof/logs; pins/profiles/screens — в новых native-runs. Оба новых PG clusters остановлены (stop **0**, status **3**), PID/pidfile отсутствуют, PG-порты закрыты. Все **15** own children завершены/reaped, **4 server endpoints + proxy** закрыты; schemas после сценариев только information_schema/public, public tables **0**, один own psql connection. Cleanup независимо перепроверен `evidence.py`. Всего **28 screenshots** (4 failure + 24 PASS), все logs/profiles/PG сохранены. Старые B6.4a/b/c failures/evidence не изменены, старые clusters не запускались.

Docs-only завершение: согласованы текущие статусы и исторические формулировки в **9 docs**, проверены **410 локальных Markdown links/anchors**, `git diff --check` PASS. Сохранённые commands/logs/runtime summaries/pins/screens сверены без исполнения приложения или новых process/socket/DB probes. SHA-256 baseline follow-up: все **355 остальных путей**, включая прежние два удаления, неизменны; общий B6.4d baseline **362 files → 17 ожидаемых modified / 345 unchanged**, без новых/пропавших файлов. Task scripts/core helpers и vendor/research сохранены. Итог — `target/verification/b6.4d/docs-final-verification.json`; новых source changes/builds/GUI/БД нет.

Исторический next после B6.4d — **B6.3b3 archive/task-cycle/recovery** — выполнен только code/pure выше; актуальный next B6.4e. Не B7/новый driver/повтор production links port/Wasmtime. OS IME/candidate window/VoiceOver, Keychain/Launch Services/Compose/deployment и полный acceptance остаются открыты.

## B6.4c — actual task runtime blocker

Исторический blocker устранён B6.4d выше; исходные три FAIL и evidence сохранены.

- Прочитаны B6.4b и B6.4a runners, каждый task script, readonly observation helper, production links/create и API/ADR. Новый `target/verification/b6.4c/run-native.py` переиспользует только observation B6.4a, не clusters; fresh UUID dirs, trusted extracted PG18.7, loopback/free ports, synthetic `_test` DB/unique schemas, scrubbed env/proxies, keys disabled, bounded child groups/reaping и `try/finally` own PG stop. Нет Launch Services/Keychain/OS dialogs/provider API/общих служб/реальных данных/полного acceptance.
- `cargo build --offline --locked -p nerveboard-server` **PASS, 18.149 s**. Existing test app актуален по input mtimes и совпал с B6.4b SHA-256 `33992a7f07e900521db2db28c00acad4862a6492f1c44865230bcbffdcdddb82`; checked plist/identity/driver, перед каждым exec readonly pin/manifest/hash. App не пересобирался, product app не запускался.
- **0/3 task scenarios PASS**: link трижды остановлен; create/assignee **не запускались** после подтверждения production defect. В link реально прошли native picker insertion, canonical UUID `p:0`, server revision 1 и exact owner/reader state (`pending=held=0`, no draft/error, reader writable=false). Остальные assertions (decoy writes/board/roles/revocation/restart, lost response/stale source/undo и assignee) остаются code-only, не runtime PASS. B8 in-flight operation restart отдельно unresolved.
- Click по пустому месту task-only paragraph ошибочно открывает read-only task card и уводит из Notes; последующий timeout — следствие. Первая попытка original selector ошибочно была классифицирована как harness issue. Два проверочных pointer-варианта не помогли; третий проверил исчезновение поверхности **сразу после click, до type/key**. Bounds `(302,195;920×80)`, click **`1220,271`**, то есть дальний нижний правый пустой край. `surface.rs::mouse_down` вызывает nearest-caret `index_at` и эмитит OpenIssue по совпавшему offset без проверки попадания в сам marker. Zero-advance U+FFFC/caret tie — гипотеза до regression, не доказанная первопричина.

| Попытка / время +03 | Verification | Native run | Результат |
| --- | --- | --- | --- |
| 02:19:30–02:19:50 | `bb2fdb74e258` | `b94c0aa319dc44ffaee5e1c6a96afcc9` | link FAIL, **17.800 s**, 3 screenshots, original center selector |
| 02:21:33–02:21:52 | `f539d02da0a5` | `da695d4e080341f982a29e99d9824101` | link FAIL, **17.282 s**, 3 screenshots, trailing top whitespace probe |
| 02:23:36–02:23:54 | `529b8821f34f` | `bc46ef45197843ad8ae9d413d6876769` | link FAIL, **17.063 s**, 3 screenshots, bottom-right probe + immediate observation |

Время — scenario runner elapsed, не benchmark. Evidence: **`target/verification/b6.4c/defect.md`**, `artifact-evidence.json`, `<verification>/issue-link/{events,proof}.jsonl`, `issue-link.log`, failure states и `target/native-runs/<run>/screens/failure-viewer.png`. Два временных harness-варианта и pure assertions удалены; scripts/test files побайтово равны входному SHA-256 baseline. Никакого production fix/ослабления assertions/timeouts/retry/pacing; burst fix не тронут.

Все **9** own child server/windows завершены/reaped, **3** server endpoints закрыты. Все **3** новых PG clusters остановлены (stop **0**, status **3**), PID/pidfile отсутствуют, PG-порты закрыты; перед остановкой только information_schema/public, public tables **0**, один собственный psql connection. Cleanup независимо перепроверен в `artifact-evidence.json`. Все dirs/logs/screens/profiles/PG сохранены; старые clusters не поднимались, удалений нет. Финальный `df` после runtime — **33 GiB available**, выше порога 3 GiB. Python pure suite финально **54 passed / 1.354 s**, AST **23** scripts + runner и `git diff --check` PASS; `final-verification.json` в том же каталоге. Scope baseline **362** files: только **8** docs изменены, **354** files (включая scripts/tests/Rust) неизменны, новых/удалённых исходников нет.

**Историческое задание после B6.4c — FIX B6.4d, выполнено выше.** Требовались failing deterministic geometry/host regression и отдельный marker hit-test: whitespace/caption/trailing area — только focus/select, настоящий marker/`note-task` button — прежний canonical UUID. Reader callbacks no-write, strict anchors/ACK-safe burst/queue/access/одна история и pointer assertion сохранены. Current isolated build и три task scripts на fresh own resources прошли; B6.3b3 больше не заблокирован этим дефектом.

## B6.3b2 — task scripts code/pure

- Только `scripts/native-issue-{link,create,assignee}.py`, малый read-only `native_task_observation.py`, новый `scripts/tests/test_native_task_scripts.py` и актуализация docs. Готовые pin/manifest/identity/env guards используются без fallback; screens/per-client profiles в fresh `target/native-runs/<UUID>/`, каждый restart — explicit прежний profile/current owned server (create owner через прежний proxy).
- BlockSurface exact text/ID/order/UTF-16 marker UUID и readonly reader, `note-task` buttons вместо Textarea/value/token geometry; Kanban/roadmap UUID selectors. Сохранены canonical note/card/board identity через exact API writes среди decoys, reader native no-write/roles/revocation, assignee/status/dates. Create: lost response→те же request ID/bytes→один issue/embed; удалённый native cross-block replacement source не восстанавливается, новое место только явно; undo embed оставляет issue. Завершённая операция проверяется после restart; in-flight restart остаётся B8. Это написанные assertions, **не runtime evidence**; нового production gap не установлено.
- `python3 -B -m unittest discover -s scripts/tests -v` — **54 passed** (35 прежних + 19 новых pure/mock), AST всех **23** Python files под `scripts` и `git diff --check` PASS. Первые повторы выявили только неполные новые mock fixtures (`auth/register.user`, POST issue vs list, canvas bounds), исправлены; production/guards/assertions не ослаблялись. Никаких actual scripts, sockets/серверов/БД/GUI/Keychain/external API в b2; existing pure SQLite fixtures остаются в общем Python-наборе.
- Исторический B6.3b2 был ограничен диском (около 381 MiB на входе, позднее 35 GiB); в B6.4c перед runtime проверены 34 GiB. Последнее наблюдение — в B6.4d выше, не гарантия будущего места. Перед будущим build повторить `df`; при <3 GiB остановиться, не чистить. Старое evidence/caches/runs/profiles/PG не удалять.

## B6.4b — ACK/status-safe fast native typing

### Причина и контракт исправления

- До fix добавлен `native_burst_keeps_current_anchors_when_ack_arrives_between_callbacks`: настоящий persistent LiveNote/TestAppContext, первый callback `В`, queued ACK без surface poll, затем остальные scalar callbacks. **FAIL exit 101**, тот же `Диапазон устарел…`; `target/verification/b6.4b/regression-before.log`. Это точное headless воспроизведение границы, не догадка по screenshot.
- `LiveNote::block_selection/command` сначала drain events. Прежний displayed token строился из общего `LiveState.version`; ACK между callbacks повышал его, хотя sync-документ/selection/anchors не менялись. Surface затем сохранял полный ввод как memory draft, а host ошибочно считал только document pending/held.
- `crates/live/src/lib.rs`: отдельный session command counter. Общий `version` всё ещё меняется на ACK/connectivity/disk status для UI polling; исходные tokens/anchors остаются валидны при ACK, duplicate/no-op peer apply, offline/reconnect **без изменения** модели/page/selection/access. Никакого drain-and-create intent из stale projection, retry/rebase или второго Editor нет.
- `sync::blocks::Revision` — opaque identity **той же** sync revision, что проверяет `Editor::check_selection`. Live сравнивает её после apply/merge, не visible text/snapshot encoding/state vector. Настоящий remote, deletion-only без роста clocks, скрытая правка с прежним видимым текстом инвалидируют intent; stale anchors с новым live envelope по-прежнему отвергаются sync. History/anchor checks не изменены. Принятые local commands/selection, page metadata кроме server revision и `set_access` (включая revoke→grant) меняют command token; другая session несовместима. `ready`, closed outgoing, archive и access независимо запрещают запись.
- IME хранит **исходный** anchored intent: status-only ACK теперь допускает commit с/без poll, ровно один packet. Unseen real remote/deleted block/selection/access change по-прежнему оставляют copyable draft без enqueue и retarget. OS IME/candidate window не моделируются.
- Host верхний статус читает актуальный child: при preedit/refused UI draft **«UI-ввод не сохранён · черновик только в памяти»**, даже pending=held=0. Reset возвращает «Синхронизировано» лишь при подтверждённой модели. Copy/departure guard сохранены.
- `native-smoke.Window.append` и duo caret-base теперь отправляют **один unpaced `type`**, без ACK/paint ожидания на каждый scalar. Exact texts/IDs/order/queue assertions сохранены. Новый `scripts/native-typing.py` воспроизводит исходную фразу одной командой и дополнительно требует revision **25**, caret 25, exact scoped SQLite/HTTP bytes, no pending/draft и полное server content из **нового** профиля. Нет injected model/debug endpoint.

### Headless/build проверки

Все Rust-команды offline/locked, macOS ARM64, результаты рабочего дерева:

- `cargo fmt --all --check` — PASS.
- Desktop `--features native-tests` и `--features native-tests,isolated-test-identity` — **57 passed** каждый (3 новых surface/native tests, прежние assertions сохранены).
- `cargo test --offline --locked -p nerveboard-live -p nerveboard-sync -p nerveboard-outbox` — PASS; затем workspace без desktop — **279 passed / 22 ignored**: live **46**, sync **152 / 5 ignored**, outbox **14**. Добавлены 4 deterministic event tests + 1 transport disconnect/reconnect test; ни PostgreSQL, ни GUI в них нет.
- Strict workspace/all-targets Clippy **обоих** feature-наборов (`-D warnings`) и обычный product `cargo check` — PASS.
- Python unittest discover — **35 passed**, включая unpaced/no-retry helper, настоящие BLOB UUID scope и exact SQLite bytes/pending/draft/WAL refusals. Rust results — `verification-final.json`, окончательный Python — `python-complete.log`; полный набор повторён после final reader fix.
- Current server build и `CARGO_NET_OFFLINE=true bash scripts/package-macos.sh --test-identity` — PASS (`package-test-3.log`), plist/ad hoc signature checked. Pinned binary SHA-256 **`33992a7f07e900521db2db28c00acad4862a6492f1c44865230bcbffdcdddb82`**, manifest identity/driver checked. Product app не собирался/не запускался. Прежний linker warning `__eh_frame` сохранён.

### Actual runtime и доказательства

Использован новый `target/verification/b6.4b/run-native.py`: после чтения переиспользует B6.4a isolation/cleanup runner, **не старые clusters**; probe вызывает новый script entrypoint. Каждый вызов создаёт новый UUID cluster/db/loopback-port, каждый сценарий — unique schema/pin/profiles. Trusted extracted PG18.7 B5.2b, scrubbed env, bounded groups/finally shutdown; без downloads/global install/services. Никакие timeouts/assertions не ослаблены.

| Проверка | Verification / cluster | Run под `target/native-runs/` | Результат |
| --- | --- | --- | --- |
| Burst 1, 01:48:26–01:48:38 +03 | `565d07cea295`, PG `58183`, PID `33010` | `e57d4d65a04642d996e56c333499d3eb` | **PASS**, 9.238 s, 3 screenshots, revision 25, HTTP/SQLite **81 bytes**, exact equality + fresh-profile reopen |
| First-run, 01:48:51–01:49:09 +03 | `db0b9ae78342`, PG `58487`, PID `33092` | `cfbf18044ecf4e6aa51169d079fd44bb` | **PASS**, 17.001 s, 11 screenshots; two Unicode blocks, IDs/order/relogin |
| Smoke | тот же новый cluster, другая schema/server | `fd611095b2a541b29f3cad193cbd2216` | **PASS**, 10.724 s, 5 screenshots; note/tasks/board/tools |
| Duo, до 01:50:02 +03 | тот же cluster, третья schema/server | `0ddd6ad2524d4ef9ba05dd8cd6798b03` | **PASS**, 42.548 s, 37 screenshots; split/move/peer/own history/join/relogin/restarts/caret |
| Burst 2, 01:50:38–01:50:49 +03 | `0e889adb1728`, PG `59201`, PID `33300` | `7def82bec5064b48baca5312422befd6` | **PASS**, 9.184 s, 3 screenshots; тот же полный контракт, revision 25 / 81 bytes |

Времена — elapsed runner, не benchmark. В обоих burst UI `ready/connected/writable=true`, `unsubmitted=false`, `pending=held=0`, error null, единственный `p`, полный **«Встреча команды в пятницу»**; host screenshot «Синхронизировано», caret в конце. `typing-proof.json`/`burst-http-snapshot.json` в каждом run. Повтор с новым reader-профилем проверяет реальное декодированное серверное содержимое, не local snapshot fallback.

Основное evidence: **`target/verification/b6.4b/artifact-evidence.json`** (manifests/hash/run/screens/cleanup), `<verification>/{summary.json,typing-probe.log,first-run.log,smoke.log,duo.log}`, per-scenario `events.jsonl`, readonly pins и профили. Исходные B6.4a failures ниже не удалены и не переписаны.

### Ранние ошибки и cleanup

- `fmt.log` — только rustfmt новых тестов; применён fmt, `fmt-final.log` PASS. Не runtime defect.
- Packaging 1: **No space left on device** в rust-objcopy, loose binary стал 1008-byte invalid output; guard отказал до исполнения. Packaging 2 повторил cached failure, не runtime. Удалены **только task-created** compile cache/test executables и повреждённый output с проверкой macOS birthtime после baseline; точные manifests `own-build-cache-removed.json`, `own-test-binaries-removed.json`, `failed-link-artifact-removed.json`. Старые artifacts/runs/profiles/PG и чужие исходники не удалены. Packaging 3 заново слинковал current test app и прошёл. Свободного места мало: перед будущим rebuild/runtime запросить отдельное согласование места/очистки; не запускать broad cargo clean/удаление прежних runs.
- Actual probe `700040e99985`/run `53dffbd1e9dc44fea880ca410e4cd1a3`: native burst уже полный/ACK 25, но **ошибка нового test reader** — ожидал string UUID вместо SQLite BLOB; assertions не пропущены, reader/pure fixture исправлены.
- `2de11544dcdc`/run `40fc214e9fb9495da85f36855950a3b6`: полный burst/revision 25 сохранён, Python SQLite 3.54 `mode=ro` отказал при чтении checkpointed WAL-mode DB. Reader теперь после exited/reaped writer требует отсутствие nonempty WAL и открывает `mode=ro&immutable=1` (без создания shm/WAL); добавлен pure negative WAL test. Exact snapshot/scope assertions не ослаблены. Это не production content failure.
- `7e9d49114501`: initdb достиг прежнего 60 s bound и был остановлен группой до сценариев/старта postmaster; summary status **4**, pidfile/PID/порт отсутствуют. Timeout не увеличен, попытка не считается PASS; следующий новый cluster прошёл с теми же bounds. Во время диагностики был длительный собственный обход compile-cache, он завершён; причина задержки initdb не доказана.
- Все **19** child server/windows от пяти запущенных native контуров завершены/reaped; **7** server endpoint ports закрыты. Все **5** запущенных PG clusters остановлены `pg_ctl -D <own> -m fast -w`, stop **0**, status **3**, postmaster PID/pidfile отсутствуют, порты закрыты; ещё один initdb-only отказ — status 4 выше. Во всех запущенных clusters после сценариев — только information_schema/public, public tables **0**, единственный собственный psql connection. Все summary/PID/ports независимо перепроверены при сборе evidence. Каталоги/синтетические данные/logs/screens сохранены.
- Финальный scope review: **358** baseline files, **19** ожидаемых modified, **2** новых (`crates/live/src/tests.rs`, `scripts/native-typing.py`), **339** неизменны, удалений нет; прежние пользовательские удаления сохранены. Просмотрены `git diff` и затронутые новые файлы; fmt/diff/AST/Python финально PASS, **386** локальных Markdown links/anchors без ошибок. `scope-review.json`, `final-verification.json`, `document-links.json`; baseline/status/patch сохранены. Свободный диск после evidence — около **385 MiB**, будущий rebuild/runtime пока не начинать без отдельно согласованного освобождения места.

**Исторический next после B6.4b заменён расследованием B6.4c и завершённым FIX B6.4d выше; актуальный next — в начале handoff.** Не B7/performance, не полный acceptance и не повторный links production port. OS IME/candidate window/VoiceOver, native offline/recovery, полная приёмка ролей, Keychain/Launch Services/Compose/deployment остаются открыты. Полный `accept-macos.sh` не запускать.

## B6.4a — actual native runtime, 23 декабря 2026

Историческое расследование ниже сохранено; его blocker устранён и проверен B6.4b выше. Формулировки «следующий FIX» относятся к передаче до исправления.

### Результаты и изоляция

- `cargo build --offline --locked -p nerveboard-server` и `CARGO_NET_OFFLINE=true bash scripts/package-macos.sh --test-identity` — exit 0; новый test app/plist/ad hoc signature, не product bundle. Сохранено прежнее linker warning `__eh_frame`/compact unwind. Rust production-код не менялся.
- До запуска исправлена obsolete `native-smoke.seed` fixture `update: []`: page identity/revision **0**, непустой массив байтов; actual checked native observation обязана дать единственный пустой `p`, без tasks/undo/redo. Это не разрешение произвольного snapshot: его декодирует production LiveNote/BlockSurface. Добавлен pure regression legacy empty/malformed bytes/wrong page/revision; общий Python-набор **34 passed**.
- Основной runtime: `python3 -B target/verification/b6.4a/run-native.py`, **01:08:52–01:10:12 +03:00**. Новый trusted extracted PG18.7 `target/n64a-0d7eb344dca5`, `127.0.0.1:61130`, DB `b64a_0d7eb344dca5_test`; три unique synthetic schemas, сервер на свободном OS-порту в каждом сценарии. Runner scrub env/driver/DB/profile, local-only socket, bounded process groups/finally shutdown; старые data dirs не открывал.
- **First-run PASS**, 22.103 s: native registration/workspace/space/note, два блока с кириллицей/emoji, exact ID/order, pending=held=0, logout/login, пустая reopened history. Run `target/native-runs/44d5bf3d7f514bf5ba48025e9daa5ad0`, **11 screenshots**.
- **Smoke PASS**, 12.860 s: seed tasks/board и revision-0 v1, native note input/ACK/HTTP revision, tasks/board/tools, возврат к тем же блокам; без provider calls. Run `target/native-runs/7594d038327f4e2fae03b3e74e8a2323`, **5 screenshots**.
- **Duo PASS**, 43.543 s: два hidden controllable окна, invite, split original `p`/new ID, move, peer `!`, own/peer undo/redo, join/undo, exact order/uniqueness, both ACK/pending=held=0, relogin, оба process restarts с reaped helpers/explicit profiles/server. Anchored caret между двумя peer inserts и native `Z` прошёл; final server revision **31**. Run `target/native-runs/c66d6b5616df4e9dafd6cae6e26369a4`, **37 screenshots**. Времена — runner elapsed, не benchmark.

### Блокер: быстрый native ввод, следующий FIX B6.4b

После зелёных scripts выполнен **отдельный** узкий probe на новом cluster/profile: login, empty `p`, caret в конец, **одна** driver-команда `type "Встреча команды в пятницу"` (реальные insertText callbacks на каждый scalar, без ACK-wait между ними). Получен отказ, **точный повтор на ещё одном новом контуре дал тот же первый error**. Никакого retry/увеличения timeout/игнорирования draft и production bugfix не было.

- Первый failure **01:10:42–01:10:51 +03:00**: verification `91504666bdd1`, run `target/native-runs/e64ffb92d9c6487ba9876d65bc3d3c7c`.
- Reproduction **01:12:05–01:12:14 +03:00**: verification `cdaffcf56087`, run `target/native-runs/6a7bb91fb6654d6eb20f064f7c65aa8f`. `typing-probe.log` заканчивается `BlockSurface refused input or holds unsent changes`; это **не flaky timeout**.
- Observation: полный UI text, `ready=true`, `connected=true`, **pending=0/held=0/error=null**, но **unsubmitted=true/writable=false**, history disabled. Screenshot явно показывает **«Диапазон устарел. Ввод не отправлен; скопируйте черновик.»**, одновременно сверху «Синхронизировано». HTTP snapshot repro — **revision 2**, **38 bytes**, содержит UTF-8 prefix `Вс`, а не полную фразу. Scoped SQLite: outbox **0 rows**, local snapshot **38 bytes**, durable draft **NULL**. Остальной текст сохранён только как UI draft observation/export/screenshot; сам memory draft завершённого процесса не durable.
- **Следующему агенту — только FIX B6.4b: status/ACK-safe fast native typing**, не B7/performance/remaining scripts. Исследовать `surface/model.rs::Input::{command,replace,poll}`, `surface.rs` 80 ms poll и `LiveNote::block_selection/command` (drain events + displayed token). Вероятная граница — ACK/status меняет токен между callbacks до очередного UI poll; конкретную причину зафиксировать regression, не угадывать. Сохранить строгий отказ для реально unseen remote/удалённого anchor/IME change, очереди/FIFO и отсутствие автоматического rebase/retry старого intent. Не лечить задержками, per-scalar ACK pacing или принудительным writable. Проверить truthful sync-vs-UI-draft status. Headless regression с ACK/status между быстрыми callbacks обязателен; затем отдельный разрешённый burst probe и повтор трёх scripts. OS IME/candidate window/VoiceOver остаются manual, stdin insertText их не принимает.

### Evidence и cleanup

Все логи/readonly observations и summaries: **`target/verification/b6.4a/`**; `artifact-evidence.json` связывает run/pin SHA-256/screens/SQLite; `0d7eb344dca5/{first-run,smoke,duo}.log` и подкаталоги `events.jsonl`. Failure: `cdaffcf56087/typing-probe/{typing-probe-failure-state.json,preserved-ui-draft.txt,failure-http-snapshot.json}`; screenshot `target/native-runs/6a7bb91fb6654d6eb20f064f7c65aa8f/screens/runtime-failure-typing-probe.png`. Первый failure также сохранён. Runner только наблюдает команды/результаты, не подменяет сценарные inputs/assertions/timeouts.

Все **13** собственных child server/windows завершены; порты пяти серверов закрыты. Каждый из **3** новых PG clusters остановлен `pg_ctl -D <own> -m fast -w`: exit **0**, последующий status **3**, PID/pidfile отсутствуют и PG-порты закрыты; PID **28027/28144/28221** отсутствуют. После каждого прогона — **нет own leftover schemas**, только information_schema/public, public tables **0**, только собственный psql connection. Каталоги/логи/синтетические данные сохранены, старые не удалялись. Финальные pure/syntax/diff/scope проверки — ниже в `target/verification/b6.4a/final-verification.json`.

## Отложенная задача: B6.3b адаптация scripts

FIX B6.4b принят, B6.3b2/b3 code/pure и B6.4d task runtime завершены. **Следующая задача — отдельно разрешённый B6.4e actual archive/task-cycle/ограниченный recovery**, точные границы/пробелы в начале handoff. Ниже сохраняются общие ограничения оставшихся scripts, не разрешение runtime:

1. Начать `git status --short`, читать AGENTS/README/handoff/[план](implementation-plan.md)/standards/testing/security/editor/ARCHITECTURE/ADR. Одна небольшая задача одному новому субагенту последовательно, внутри не делегировать; коммит/публикация только по отдельному поручению.
2. B6.3b3 убрал legacy raw update/oversized live restore assumptions из `native-archive/task-cycle/recovery`; [v1 stale/held/draft контракт](editor.md#persistent-block-open-и-transport-b33) не менялся. Не принимать pure witness за native held/large-undo PASS и не добавлять production feature в script-port. Settings/server-switch/mods — следующие code-срезы после B6.4e. Core `duo.pinned_client/window` и `smoke.Window` готовы — не переписывать их/guards. `NOTE_INPUT + value` явно отказывает; task presentation — `note-task` кнопки/UUID и `block-note-state` markers. Production links/create уже ported B6.2b; не делать заново.
3. У оставшихся callers исправить explicit profile/server на **каждом** старте/restart, screenshots в own target namespace. `native-bundle.desktop(..., server=…)` не принимает implicit server/direct fallback. `native-server-switch` со старым пустым server/saved-server ожиданием не соответствует test identity: сценарий должен передавать текущий owned endpoint явно, а не читать реальный saved default. Для mods заменить `seed_drafts` (legacy `outbox.sqlite3`/`drafts/*.txt`/`draft_id`) на scoped `notes-v1/<profile>/outbox.sqlite3` и readable SQLite draft/held overview. Начать pure/mock checks без БД/GUI.
4. Основные actual first-run/smoke/duo повторно прошли **B6.4b без per-scalar pacing**, два burst probes тоже PASS; task link/create/assignee прошли B6.4d, включая проверенные там роли/отзыв. Для следующих scripts на отдельно разрешённом прогоне заново сверить owned synthetic DB/новую схему/порт/профили и конкретный test bundle; перед build проверить ≥3 GiB, ничего не удалять. `CARGO_NET_OFFLINE=true bash scripts/package-macos.sh --test-identity` только собирает test app; безопасный handshake не открывает GUI. Full runner/deployment, OS IME/candidate/VoiceOver, native offline/recovery и полная приёмка ролей остаются отдельными задачами. Без разрешения не запускать DB/Docker/API/GUI.
5. `native-nervbot.py` намеренно заблокирован до сервера/API/OS. Будущий port — только synthetic `nervboard-test-…` keys/local mock/test manifest service и bounded own cleanup; actual Keychain — отдельное разрешение. Не снимать guard, не читать/писать/удалять ключи и не выполнять `--openrouter`. `mock=…` process-only; `keychain=True` без NERVBOT_* не маскирует сохранённый test-профиль.
6. `accept-macos.sh` всё ещё содержит product packaging/deployment и старый glob scripts: **не запускать целиком и не считать ready**. B6.3b1 адаптировал только три основных сценария; остальные намеренно broken/fail-closed до port.
7. Не брать B7/rich editing, новый driver framework или performance fix. Большой unbroken UI draft — отдельный [долг](technical-debt.md#модель-блочного-редактора) до B9. Held отказ — без explicit resolution/retry; сохранять FIFO/draft/departure guard. Старые профили/PG-каталоги не удалять и не переиспользовать автоматически.

## B6.3b1 основные native scripts

### Изменения и границы

- `scripts/native-{first-run,smoke,duo}.py`: общий существующий `Window` перенесён в smoke (duo alias сохранён). Core читают test-support observation вместо Textarea/value, ожидают ready независимо от undo, exact block text/ID/order/uniqueness и acknowledged queue. Input идёт только click/key/type/native callbacks; нет set_model/fake DOM value/debug endpoint/full-text runtime adapter.
- `apps/desktop/src/notes/surface.rs`: feature-only readonly `block-note-state` JSON label с projection/markers/selection/status; обычное accessible имя поверхности не меняется. `surface/tests.rs`: новый TestAppContext regression для реального reader/пустой истории/input/split/move/preedit; прежний host test дополнен UUID marker assertion. [Точный контракт](testing.md#основные-native-scripts-b63b1).
- `scripts/native_identity.py`: `create_run`/`pin_client` из checked test bundle, readonly manifest identity+SHA-256; verification до каждого exec. `profile_path` принимает корректные run/client компоненты, отвергает redirect/sibling escape; client root того же pin-run. Env — platform/locale allowlist, без inherited secrets/proxy/DB/capabilities. Child всегда reaped после terminate/kill; restart только с explicit собственным профилем и server. Main artifacts/profiles остаются под новым `target/native-runs/<UUID>/`, не `/tmp`/binary.parent/product app. Прежние runs не удаляются.
- First-run добавляет два блока/Unicode/relogin, smoke сохраняет tabs notes/tasks/board/tools без provider/OS вызовов. Duo описывает первый roadmap-сценарий split/move + peer input + own undo/redo, join/undo, exact two-client IDs/order, relogin/process restart и anchored caret до/после двух peer inserts. У Kit `type` callback на scalar: один peer `!` — один шаг undo; pacing длинного append на b1 удалён B6.4b, refusal не повторяется. Старое ожидание full-text replacement/diff cursor не применимо. B6.3b1 — code adaptation, **не GUI evidence**; поздний actual PASS B6.4b выше не закрывает concurrent/offline/IME acceptance.
- `scripts/tests/test_native_core_scripts.py`: 14 новых pure/mock tests pin/manifest/hash/readonly/no source fallback, unsafe paths/env/profile/restart, child kill+reap, reader/selectors/task markers/ready without undo, actual protocol input encoding и entrypoints. Прежние 19 тестов сохранены. README/testing/implementation-plan/handoff/security/editor обновлены по scope b1 и next b2; архитектура/roadmap не объявляют закрытие этапа.

### Проверки B6.3b1

macOS ARM64, offline/locked, только рабочее дерево (не revision/release):

```sh
python3 -B -m unittest discover -s scripts/tests -v
cargo fmt --all --check
cargo test --offline --locked -p nerveboard-desktop --features native-tests
cargo test --offline --locked -p nerveboard-desktop --features native-tests,isolated-test-identity
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests,nerveboard-desktop/isolated-test-identity -- -D warnings
cargo check --offline --locked -p nerveboard-desktop
CARGO_NET_OFFLINE=true bash scripts/package-macos.sh --test-identity
```

Python **33 passed**; desktop **54 passed** в каждом наборе без/с identity. Fmt, strict Clippy, product compile passed; Python AST syntax **20 файлов**, `git diff --check` passed. Новый `target/native-test/debug/Nervboard Native Test.app` собран, plist lint/ad hoc подпись проверены packager; не product app/Launch Services. Linker сохранил прежнее warning `__eh_frame`/compact unwind; strict Clippy зелёный. **GUI/DB/Docker/API/Keychain/OS dialogs/OS IME не запускались**, headless tests используют только test platform и loopback mock, не приложение.

Логи: `target/verification/b6.3b1/verification.json`, `python.log`, `desktop-native.log`, `desktop-2.log`, `clippy.log`, `product-check.log`, `package-test.log`; финальные pure/fmt/diff проверки — `supplemental-verification.json`/`python-final.log`, packaged manifest/protocol — `artifact.json`. Ранний `desktop.log` — только compile failure нового assertion (`disabled()` возвращает `Option<bool>`, исправлено на exact `Some(true)`), без runtime; следующий `desktop-2.log` зелёный. Начальный fmt-check показал только форматирование нового Rust-кода, применён rustfmt. SHA-256 baseline **357 файлов**: **14** ожидаемых modified, **1** новый test file, **343** неизменны, удалений нет; `scope-review.json`. Сохранены прежние удаления legacy files, vendor/research и остальные пользовательские изменения. Проверены **363** локальные Markdown links/anchors, ошибок нет (`document-links.json`). Полный workspace runtime/PG18/acceptance не повторялись.

## B6.3a native test identity

### Реализация и security choices

- Единый `packaging/macos/identities.json`; `apps/desktop/build.rs` выбирает запись по feature, проверяя различие всех трёх полей. `identity.rs` содержит compile-time constants, безопасный manifest handshake и centralized guards. Runtime env никогда не задаёт Keychain service. Product values сохранены; test app **не portable deployment artifact**, его root привязан к исходной копии при компиляции. [Основная политика/точные значения](security.md#изоляция-native-test-identity-b63a).
- `main` выполняет handshake либо startup guard **до** Tokio/GPUI/device profile; `auth` не берёт saved/default server для test app и проверяет изменённый UI адрес до запроса. Desktop profile/auth/settings data-dir идут через identity guard. `bot_profile` и Settings model/probe path ограничены explicit local mock; все get/put/delete/rollback используют один selected service. В Rust tests device-dir и все vault wrappers отказывают до OS, включая product-native-tests без identity. Task-card fixture явно передаёт собственный временный target root через test-only Desktop field; production shell не получает override.
- `package-macos.sh --test-identity` debug включает обе features, рендерит plist из общего manifest, безопасно проверяет binary identity, создаёт/подписывает только `target/native-test/debug/Nervboard Native Test.app`; обычная упаковка сохраняет product identity/output. Общий Cargo cache `target/debug` может быть заменён последующей сборкой, поэтому Python CLIENT — **внутри test bundle**, не loose/product binary. `--release --test-identity` предусмотрен без driver, но в этой задаче не собирался.
- `scripts/native_identity.py`: exact path/manifest/driver checks, до handshake execution проверяет protocol marker (старый бинарник мог проигнорировать флаг и открыть GUI), target/native-runs path/loopback URL/unique run selection, env scrub, отдельные synthetic mock/Keychain capabilities. `native-bundle` больше не фабрикует product bundle и не ищет app по имени; bundle и direct helpers fail-closed без нового artifact/explicit profile/server. Проверены все bundle consumers: mods/settings-roles/NervBot; acceptance product artifacts только проверяет, не открывает. Сценарные действия/геометрия и legacy drafts в B6.3a **не портированы**.

### Проверки B6.3a

Все финальные команды — offline/locked, macOS ARM64; результаты рабочего дерева, не отдельной ревизии:

- `cargo test --offline --locked -p nerveboard-desktop --features native-tests` — **53 passed** (47 прежних + 5 identity + 1 vault refusal).
- Та же команда с `--features native-tests,isolated-test-identity` — **53 passed**; отдельно `--features isolated-test-identity identity::` — **5 passed**, без driver feature.
- `cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests,nerveboard-desktop/isolated-test-identity -- -D warnings` — passed; `cargo check --offline --locked -p nerveboard-desktop` — passed (обычный product).
- Python unittest discover — **19 passed**, включая 6 прежних DB URL tests без соединений и packager argument selection для product/test debug/release в системном `/bin/bash` со stub cargo/python (без реальной product упаковки); Rust fmt, Bash syntax, Python AST syntax и `git diff --check` passed. Проверены **275** локальных Markdown links/anchors, ошибок нет.
- `CARGO_NET_OFFLINE=true bash scripts/package-macos.sh --test-identity` — новый test app собран, plist lint и local ad hoc `codesign --verify --strict` passed. Проверен безопасный CLI manifest/plist; **не запуск app/Launch Services**. Product `.app`/release package не пересобирались и не заменялись. Линкер при сборке предупреждал о размере `__eh_frame`/compact unwind; strict Clippy зелёный, это не проверка runtime exception handling.

Логи: `target/verification/b6.3a/`, финальные команды/результаты — `final-verification.json`, artifact manifest — `accepted-10.log`, ссылки — `document-links.json`. Ранние failures сохранены: `rust-2.log` — 5 старых task-card tests зависели от implicit device-dir и не создавали editor с identity; `final-{1,2,3,4}.log` — попытка скрыть `note_outbox_path` в cfg(test) сломала компиляцию production Settings caller. Метод восстановлен; headless shell получил explicit fixture, device-dir теперь запрещён в cfg(test), а не ослаблен. Final review выявил Bash 3.2 `nounset` на пустом массиве default product packaging (`bash3-empty-array-repro.log`): исправлено guarded expansion, добавлен pure regression четырёх flag combinations, actual product app не тронут. `verified-*`, `complete-*`, `accepted-*` и итоговые supplemental commands — зелёные повторы. Полный workspace runtime/PG18 в B6.3a не повторялся; последний B5.3 результат ниже. Нет actual Keychain/GUI/OS IME/API/Docker/DB приёмки.

## B5.3 legacy cleanup

- **Удалены 5 заменённых подсистем/путей:** sync XML `Note`/merge/diff/remap_offsets; LiveNote text open/open_persistent/edit/undo/UndoDraft и `Document::Text/Blocks`; legacy recovery/rebase/pipelined transport; `Persistence::Text/Blocks` и default-path writer; outbox packet-only/default-path/pending/restore/file archive/index/profile APIs. Физически удалены **2 source/test files**: `crates/sync/src/diff.rs`, `crates/sync/tests/note.rs`. `Error` и checked panic boundary sync сохранены для blocks.
- Единственный `BlockEditor` и `BlockStorage`, один пакет в полёте. `open_blocks`/`open_blocks_persistent` сохранены без массового rename. `LiveState.blocks` остаётся optional до первого checked snapshot, legacy `LiveState.text` удалён. `Draft = Arc<str>` вместо Text/File enum; host всегда копирует читаемый экспорт, Settings остаётся на scoped SQLite overview. UI-only preedit/refusal draft по-прежнему отдельно.
- Outbox пишет только исходные packet+full snapshot атомарно/CAS, читает `restore_local`, экспортирует `save_draft`, не скрывая held tail. Новая `outbox_recovery` — только seq-барьер без `draft_id`; старые файлы/таблицы не мигрируются и не чистятся. Production namespace `notes-v1/<server+user hash>/outbox.sqlite3` не изменён. Негативные missing-snapshot fixtures используют SQL, не production legacy writer. Outbox/B3.1 остаются opaque-byte boundary, включая malformed/rejected bytes.
- Wrong-schema fixtures server/sync/live/E2E используют неизменные корректные Yjs V1 bytes (`Y.Text default`, replica 126), не production legacy constructor. Декодируемость/неправильная схема проверяется sync regression.
- Удалены 3 gpdoc dev-dependencies и прямая sync `similar`; Cargo.lock offline пересчитан, gpdoc больше нет в workspace graph, `similar` остаётся зависимостью GPUI. Самостоятельные gpdoc experiments/их manifests и lockfiles не изменены; path `vendor/y-octo` и одна версия в graph сохранены.

### Тесты: перенос, а не ослабление инвариантов

Полная карта **legacy → v1**: [testing](testing.md#legacy-cleanup-b53). Сохранены все прежние **147 sync v1 tests / 5 ignored**, **38 live v1 tests**, **8 snapshot outbox tests**, **47 desktop tests**. Старые 6 outbox tests перенесены на snapshot API (FIFO/WAL/process exit/readers/dedup/ACK/scope/draft/overview), не выброшены. Добавлены 5 публичных sync regressions (три автора/повторы/reopen, Unicode clear+peer emoji+undo, UTF-16 replacements/one-step roundtrip, delete-set packet isolation, malformed/truncated/hidden/erased state с историей) и 3 прямых live-переноса (silent timeout, handshake drop, overlimit refusal+history). Расширены v1 offline reconnect на ввод без сети и две локальные undo, refusal на forbidden/page_full/invalid_update/page_archived с draft/held.

14 legacy sync tests и 9 legacy live tests сняты вместе с API. Полезные гарантии перенесены/имеют явные equivalent tests по ссылке выше. Намеренно не сохраняются gpdoc↔XML interoperability, full-text diff/remap algorithm и archive/retire-and-resume: новый контракт stale-refusal/held-tail/предварительная проверка undo не выполняет прежние обходы. Нет автоматического retry/retiring или сброса истории ради большого undo.

### Проверки рабочего дерева

Все финальные команды offline/locked, macOS ARM64, exit 0:

```sh
cargo fmt --all --check
cargo test --offline --locked --workspace --exclude nerveboard-desktop
cargo test --offline --locked -p nerveboard-desktop --features native-tests
cargo clippy --offline --locked --workspace --all-targets --features nerveboard-desktop/native-tests -- -D warnings
cargo test --offline --locked -p nerveboard-e2e --no-run -- --ignored
cargo check --offline --locked -p nerveboard-desktop
cargo tree --offline --locked -i y-octo
git diff --check
```

Workspace **274 passed / 22 ignored** (live **41**, outbox **14**, sync **152 / 5 ignored**, E2E **3 / 16 ignored**, server **12 / 1 ignored**), doc-tests 0; desktop **47 passed**. Fmt/strict Clippy/normal desktop/ignored compile прошли. Логи и baseline — `target/verification/b5.3/`, окончательные команды/сверка — `final-verification.json`.

Просмотрены Git diff и затронутые runtime/tests. SHA-256 baseline **352 файлов**: **34** ожидаемых modified, **2** removed, **2** new, остальные **316** неизменны, включая research/vendor. Архив handoff после вступления побайтово равен исходному. Проверены **384** локальных Markdown-ссылки/якоря, ошибок нет. Финальная проверка whitespace сначала нашла лишнюю пустую строку EOF sync/Cargo.toml, исправлена; ошибки Rust/тестов к этому моменту уже отсутствовали.

Ранние ошибки сохранены: `tests-initial.log`/`tests-2.log` — пропущенный unit-test caller Document и импорты child-process harness после уборки; `tests-3.log` — test пытался получить displayed token до первого валидного snapshot (теперь явно asserts отсутствие view/Push/disk snapshot). `workspace.log` — wrong-schema replica 7 совпала с golden fixture ID и пакет стал idempotent no-op; fixture переведена на свободную 126, assertions неизменности/отказа не ослаблены. `workspace-2.log`, `desktop.log`, `clippy.log` зелёные; финальные логи отдельно. Runtime cleanup defects не обнаружены, сторонние feature improvements не брались.

Dependency checks отдельно **не зелёные**: offline `cargo audit --no-fetch --stale` exit 1 — 3 advisory уже закреплённого wasmtime 48.0.11 + 6 unmaintained warnings; `cargo deny --offline --locked check` exit 5 — license/advisory errors, bans/sources passed. Сеть не использовалась. [Долг/точные ID](technical-debt.md#зависимости) обновлён, upgrade/policy не включены в cleanup.

### Runtime PG18 после cleanup

Перед запуском прочитан `target/verification/b5.2-pg18-63ee22c57377/run-pg18.py`: новый UUID-каталог `exist_ok=False`, synthetic `_test` role/db, scrub PG/DATABASE/NERVBOT env, только loopback/free port и собственный socket, bounded subprocess groups, `try/finally pg_ctl -D <own> stop`, проверки PID/pidfile/порта. Trusted extracted binaries B5.2b, без download/global install/services/Docker/Keychain/GUI/API.

Команда: `python3 -B target/verification/b5.2-pg18-63ee22c57377/run-pg18.py` — два прогона exit 0, каждый на новом cluster. Финальный после последнего runtime cleanup: `target/e2e-pg18-7796178810c8`, `127.0.0.1:55106`, DB `b52b_7796178810c8_test`. **16/16 ignored E2E + 1/1 server ownership PG-test passed**, runner elapsed 9.898 s / 1.428 s (не benchmark). Shutdown exit 0; status exit 3, postmaster PID **18560** отсутствует, pidfile отсутствует, порт закрыт; тестовые схемы удалены/public пуст. Старые PG14/PG18 каталоги не открывались. Логи `target/verification/b5.2-pg18-63ee22c57377/7796178810c8-*`, summary и `target/verification/b5.3/pg18-runtime-final.log`. Первый зелёный прогон сохранён: cluster `8413c30a17c0`, порт 49723, PID 16032 остановлен, 30.956 s / 9.622 s с compile; `pg18-runtime.log`/`8413c30a17c0-*`.

## Предыдущие срезы и входные якоря

Полная история B6.1/B6.2a/B6.2b сохранена в [handoff-before-b5.3.md](handoff-before-b5.3.md); более ранняя — в [handoff-before-b6.md](handoff-before-b6.md). Это архивные результаты, не описание текущих API.

### B6.2b: production host/caller switch
[Срез B6.2b](handoff-before-b5.3.md#b62b-production-hostcaller-switch), [проверки](handoff-before-b5.3.md#проверки-b62b).
### Проверки B6.2b
[Исторические 47 desktop/47 live/14 outbox/161 sync](handoff-before-b5.3.md#проверки-b62b).
### B6.2a: структурный native surface
[Срез B6.2a](handoff-before-b5.3.md#b62a-структурный-native-surface).
### B6.1: нативная поверхность ввода
[Срез B6.1](handoff-before-b5.3.md#b61-нативная-поверхность-ввода).
### Проверки B6.1
[Исторические проверки](handoff-before-b5.3.md#проверки-b61).
### B1: изоляция dev/test-контура
[B1](handoff-before-b6.md#b1-изоляция-devtest-контура).
### B2: контракт блочных команд LiveNote
[B2](handoff-before-b6.md#b2-контракт-блочных-команд-livenote).
### B3.1: чистое восстановление FIFO v1
[B3.1](handoff-before-b6.md#b31-чистое-восстановление-fifo-v1).
### B3.2: дисковый контракт v1
[B3.2](handoff-before-b6.md#b32-дисковый-контракт-v1).
### B3.3: persistent block open и transport
[B3.3](handoff-before-b6.md#b33-persistent-block-open-и-transport).
### B4: серверный v1-срез
[B4](handoff-before-b6.md#b4-серверный-v1-срез).
### B5.1: сетевые E2E и фикстуры v1
[B5.1](handoff-before-b6.md#b51-сетевые-e2e-и-фикстуры-v1).
### B5.2: runtime-попытка на изолированном PG14
[PG14](handoff-before-b6.md#b52-runtime-попытка-на-изолированном-pg14), migration failure до assertions, не поддержка major.
### B5.2b: runtime-приёмка на изолированном PG18
[Первый PG18 runtime/provenance](handoff-before-b6.md#b52b-runtime-приёмка-на-изолированном-pg18); повтор после cleanup выше.
