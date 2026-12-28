# Состояние исполнения Launchy Preview

Чекпоинт 28.12.2026: ветка `agent/launchy-preview`, база dev `c59c794b05b038b8932335287c3a75dc47062440`. Реализация и workflow локально, нового коммита и push нет. Пользовательский untracked `opencode.json` не относится к реализации.

| Этап | Локально | Windows CI | Доказательства / остаток |
|---|---|---|---|
| 00 | PASS | BLOCKED | MCP: `beta-tank`, `dev` на базе; ветка ещё не отправлена, инструментов чтения Actions/logs/artifacts нет, `gh` без входа |
| 01 | PASS | PENDING | fmt, Linux/MSVC Clippy и L/G/V прошли; нативная линковка и ZIP ожидают W |
| 02 | PASS | PENDING | A1 8/8, ревью COM/ABI выполнено; A2 только проверка типов; A3 `SKIP: hardware` |
| 03 | PASS | PENDING | Core 10/10, C1–C4 и независимое ревью Shutdown |
| 04 | PASS | PENDING | Store 12/12, CLI 7/7, пример `docs/config.md`; повторное ревью замены выполнено, Windows S2 ожидает W |
| 05 | PASS | PENDING | P1 9/9, независимое ревью Win32; нативные P2/P3/K2 и повтор K2 из ZIP не запускались |
| 06 | PASS | PENDING | V1 1/1, 44 PNG обеих тем при 100%/150%, лично просмотрены выборки; ревью UI прошло |
| 07 | PASS | PENDING | G 11/11, включая U1–U4 и E1 с CLI `show`; повтор E1 на W |
| 08 | BLOCKED | PENDING | README, smoke и сценарий упаковки готовы; нет прогона W и ZIP по проверенному SHA |

`TODO` → `IN PROGRESS` → `PASS` либо `BLOCKED` с причиной. `PENDING` — ждём внешний результат. `SKIP` — только для условной проверки с объяснением; не засчитывать как PASS. Допустимо подтвердить несколько этапов одним прогоном CI на содержащей их ревизии.

**Следующий шаг:** владельцу закоммитить и отправить `agent/launchy-preview` с `.github/workflows/ci.yml`, передать SHA и ссылку на прогон. Для проверки [08](08-preview.md) нужны чтение Actions с логами и скачиванием артефактов либо выгрузка логов обоих заданий и артефактов `preview-<SHA>`, `frames-<SHA>`. [Промпт для продолжения](RESUME.md).

**Разрешения на запись в GitHub:** владелец разрешил создать локальную ветку `agent/launchy-preview`, push делает сам по готовности. Внешних записей нет.

**Передача владельцу.** `git add --dry-run` по списку ниже показал 68 изменённых или новых файлов. Индекс пуст. Перед отправкой проверьте состав коммита:

```sh
git add -- .github/workflows/ci.yml .gitignore Cargo.lock Cargo.toml README.md crates docs plans/CONTRACTS.md plans/RESUME.md plans/STATUS.md rust-toolchain.toml scripts
git diff --cached --stat
git diff --cached --check
git commit -m "Implement Launchy 0.1.0-preview.1 and Windows preview CI"
git push -u origin agent/launchy-preview
```

Контрольная сумма входов сборки и упаковки на Linux: `9b34d3478fe68ad5d9c5fe9f96fd12fa42c66af1ff4e2d572f92d5867367c1a3`. Это локальная сверка до появления SHA коммита и ZIP. В изолированной копии этих 65 файлов прошли Cargo metadata, тесты Python, `THIRD-PARTY.txt` получился побайтно идентичным.

```sh
git ls-files -co --exclude-standard -z -- .github/workflows/ci.yml Cargo.lock Cargo.toml LICENSE README.md crates docs rust-toolchain.toml scripts | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum
```

**Активные поручения:** нет. **Preview Blocked** до нативных проверок и сверки артефакта.

## Журнал

28.12.2026 · Свежий `pro` завершил статическое ревью исправлений 08 без существенных замечаний. Финальная сверка GitHub MCP: доступны `dev` на базе и `main`, workflow реализации на `dev` нет. Инструменты и ресурсы MCP для Actions не обнаружены; ссылки на запуск, SHA кандидата и ZIP отсутствуют. Владелец отправляет ветку.

28.12.2026 · Кандидат 08 на `c59c794` с локальными изменениями. Ведущий повторил L/G/V: 29 + 17 + 11 + 1, `cargo test --locked --workspace --features visual-tests` через PowerShell на Linux: 58 passed, 0 failed, 0 ignored. `cargo fmt --all -- --check`, обе Linux Clippy и кросс-Clippy MSVC workspace `--all-targets -- -D warnings`, MSVC check CLI/Windows `--all-targets` прошли. `pro` проверил замену Store; при отказе и замены, и очистки на диске может остаться временный JSON, сообщается основная ошибка. Усилен нативный P3: при Shutdown второму экземпляру разрешается показать окно только после выхода первого, добавлены нижние границы тайм-аутов. Локально только компиляция теста. Для W ожидаются минимум 59 успешных libtest, единственный ignored — A3, отдельные маркеры P2/K2/P3 и K2 из ZIP. Интерактивные фокус, DPI, диалог, запуск GUI и оценка внешнего вида Windows 11 остаются непроверенными.

28.12.2026 · `pro` добавили сверку точных ID и итогов libtest, регрессионные тесты и уведомления AccessKit/Chromium, Taffy, Rust std. Ведущий: `python3 -B -m unittest discover -s scripts` 20/20, `check_ci.py linux` на свежем логе и 44 PNG прошёл, `notices.py` собрал 366 пакетов и Rust 1.101. Три файла `scripts/licenses/` совпали с upstream. В официальном архиве `rustc-1.101.0-x86_64-pc-windows-msvc` после сверки SHA-256 с манифестом подтверждено наличие всех шести нужных файлов уведомлений. Для SeaHash 4.1.0 применены MIT и авторы из опубликованного манифеста, отдельного файла в crate нет, оригинал upstream не подтверждён. Повторена PowerShell-фикстура с финальным `THIRD-PARTY.txt` и CP437: положительный сценарий и четыре отрицательных успешны.

28.12.2026 · По замечанию ревью Windows S2 усилен: обычный читатель удерживает файл во время двадцати замен, старый дескриптор читает прежний JSON; отдельный тест Windows запрещает удаление и проверяет отказ без потери данных. `tempfile` 3.27 вызывает только `MoveFileExW`; после `keep()` используем `std::fs::rename` с поддержкой открытых читателей в Rust 1.101 ([тест std](https://github.com/rust-lang/rust/blob/1.101.0/library/std/src/fs/tests.rs), `test_rename_file_over_open_file`). Добавлена проверка удаления временного файла при ошибке rename. Linux `cargo test --locked -p launchy-store` 12 passed, 0 failed, 0 ignored; fmt и MSVC Clippy Store `--all-targets` прошли. Нативное поведение ожидает W.

28.12.2026 · Ревью 08. `pro` исправил поиск единственного каталога с шейдерами, теперь проверяются точные имена 16 `.cso`, DXBC и байты. Ведущий повторил 8/8 тестов `test_check_assets.py`. На Linux доступны временные actionlint 1.7.12 и PowerShell 7.7.1, проверены SHA-256 загрузок. Синтаксис workflow, шагов и `package.ps1` прошёл проверку. `cargo test --locked --workspace --features visual-tests` через `pwsh` с `Tee-Object`: 57/57 до изменения S2. На фикстуре упаковки воспроизведён ложный отказ по маркеру K2 при CP437, после явного выбора UTF-8 проверены архивирование, распаковка, контрольная сумма, Unicode, запуск Linux CLI, отказ при отсутствии шейдера, неверном пути и кодах выхода 6 и 5. PE, Windows-команды и маркер K2 имитировались, это не W и не Preview ZIP.

28.12.2026 · Ведущий повторил на Linux L (28 + 17), G (11), V (1), итого 57 passed, 0 failed, 0 ignored. `check_ci.check` подтвердил лог и 44 PNG, `notices.py` — 366 пакетов. fmt, обе Linux Clippy, MSVC check CLI/Windows и MSVC Clippy workspace с `--all-targets` прошли. CLI не тянет GPUI, у production UI одна GPUI 0.3.0 без driver/test-support. На чистом примере с `cargo +1.101.0 build --release` обнаружены три `*/out` для одного пакета; на временном дереве с дополнительным `out` воспроизведён сбой `check_assets.py` (`too many values to unpack`).

28.12.2026 · Возобновление 08. Ветка и HEAD совпадают с чекпоинтом, состав изменений тот же. GitHub MCP: `get_me` → `beta-tank`, `list_branches` → `dev` и `main`; `get_commit(dev)` совпал с HEAD, `agent/launchy-preview` на сервере отсутствует. Сверены SHA трёх закреплённых Actions с тегами. В каталоге MCP нет инструментов Actions для workflow, runs, логов и артефактов. Вне проекта `opencode mcp list` пуст, `gh auth status` без входа, анонимный REST для репозитория, workflow, runs и артефактов вернул 404. Внешних записей нет.

28.12.2026 · Передача на прежней базе с незакоммиченной реализацией. Ведущий повторил на Linux `cargo test --locked` (28/28), `cargo test --locked -p launchy-windows` (17/17), `cargo test --locked -p launchy-ui` (11/11), `cargo test --locked -p launchy-ui --features visual-tests --test rendering` (1/1) и `cargo test --locked --workspace --features visual-tests` (57 passed, 0 failed, 0 ignored). `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets` с/без `--features visual-tests` и `cargo clippy --locked --workspace --target x86_64-pc-windows-msvc --all-targets` с `-- -D warnings` прошли. Кросс `cargo check` MSVC для CLI/Win32 `--all-targets` и для двух production-целей прошёл; локальные Windows debug-шейдеры — заглушки GPUI, нативная линковка не проверена. GPUI отсутствует в дереве CLI, `driver` и `test-support` не включены в production-граф UI.

28.12.2026 · Ревью и регрессии 03–07. Сохранение неизменённого Auto CloseApp сохраняет связь; битые профили отклоняются при декодировании. C3/C4 проверяют готовность после дедлайна и новый снимок процессов для Shutdown. Store отклоняет JSON-массивы вместо объектов, канонизирует каталог перед Windows-заменой; добавлены гонка revision, независимый читатель, дедлайны проверки Busy и Windows-тест длинного пути/блокированной замены. Win32 учитывает локальные junction, прекращает отправку `WM_CLOSE` по дедлайну и ждёт выхода при частичной доставке. Принадлежность HWND проверяется непосредственно перед отправкой; у Win32 нет атомарного аналога условного `PostMessageW`, остаточное окно гонки задокументировано в коде. `pro` усилил K2/P2/P3 реальным helper, проверкой выхода по handles, изоляцией потоков и ограниченным ожиданием. В UI проверены доступность Reload после отмены, возврат фокуса, ожидающий ответ редактора при отмене закрытия, копирование удалённого черновика и прогресс при изменении ширины. V1 проверяет на пикселях контур Shutdown и выбор Open/Close App.

28.12.2026 · Этап 08. `main` подготовил `README.md` и `docs/smoke-windows.md`. После независимого `pro`-ревью убран кэш `target`; публикация артефакта зависит от Linux и Windows. `scripts/check_ci.py` проверен на реальном Linux-логе и 44 PNG, отклоняет отсутствие V1 и фильтрацию тестов. `python3 scripts/notices.py …` собрал уведомления для 366 пакетов; локальные проверки выявляют отсутствие обязательных notice-файлов и встроенных ресурсов на тестовых данных. `package.ps1` проверяет PE, прямые DLL/VC++ зависимости, ресурсы распакованного GUI, SHA-256 и путь к CLI из ZIP по маркеру K2. Скрипт не исполнялся (`pwsh` локально отсутствует); настоящие EXE, ресурсы и архив ещё не проверены. `get_me` MCP вернул `beta-tank`, `get_commit(dev)` — базовый SHA, `get_commit(agent/launchy-preview)` — коммит не найден. Ссылок на прогон и артефакты пока нет.

27.12 · 02, 04–07, та же база. Кросс `cargo check --locked --target x86_64-pc-windows-msvc -p launchy-windows -p launchy-cli --all-targets` PASS. Проверены CLI list/show на docs/config, неизвестный UUID → 2. `show` дополнен именами файлов и устройств после падающего теста. Потоки потомков перенаправлены в null, в K2 добавлены контроль вывода и времени. Независимый pro сверил COM, время жизни и ABI. Воспроизведён AccessDenied от чтения подписи при переключении по ID, исключено чтение подписей для этой операции, `cargo test --locked -p launchy-windows` 14/14. A3 допускает разделённые изначальные роли. Ведущий подключил Studio с реальными портами, прогоны вынесены в отдельный поток. Первые G 4/4; V1: просмотр кадров обеих тем показал недостаточное выделение Shutdown и скрытый после завершения ошибочный шаг на 800×560. Проверка видимости упала, после исправления автопрокрутки V1 1/1. SSH ls-remote: host key verification failed, `opencode mcp list` за пределами проекта пуст.

27.12.2026 · Возобновление на `agent/launchy-preview` c59c794: изменены .gitignore, CONTRACTS, STATUS; untracked .github, Cargo.*, crates, docs, rust-toolchain, scripts, RESUME и отдельный пользовательский файл (не читать и не включать). GitHub MCP в каталоге отсутствует, gh без авторизации, origin beta-tank/launchy, отправка владельцем. Исходный Linux `cargo test --locked --workspace --features visual-tests`: 36/36, включая F1 и 13 тестов адаптеров. MSVC clippy --all-targets обнаружил незавершённый перенос BOOL и Error::from_thread в win32.rs.

27.12.2026 · Чекпоинт. Ведущий повторил Linux `cargo test --locked`: 21 passed, 0 failed, 0 ignored (CLI 3, core 9, store 9, включая S3 с независимыми процессами и аварийным выходом). `cargo test --locked -p launchy-ui --features visual-tests` 2/2, только F1. Проверен реальный кадр после исправления цвета. `cargo clippy --locked -p launchy-core --all-targets -- -D warnings` PASS. Кросс-clippy UI проходил до подключения process; нативных запусков нет. scripts/notices.py собрал текст на Linux, комплектность не проверена. Повторный запрос к GitHub после сообщения владельца: каталог пуст, CLI без серверов. В новом сеансе перепроверить доступ.

05 · 27.12, локальная ветка, база c59c794 с изменениями 01–04. Порты утверждены, адаптер аудио на проверке, CLI подключается после store. `cargo test --locked -p launchy-core` 7/7. Повтор MCP: namespace отсутствует, CLI mcp list пуст.

03–04 · 27.12, та же база + изменения 01–03 и тестовые заготовки 04/05. Дубликаты suppressed: воспроизведён сбой decoding, добавлена проверка длины до/после построения множества. C1/C2 у автора 5/5. F1 подтверждён в workspace.

01 · Прогон изолированных G/V (те же src и tests UI, временный манифест во время разработки модели): 2/2. Отрицательный контроль с отключённым инкрементом: 0 вместо 1, тест упал. Просмотр PNG выявил белую кнопку вместо акцента; воспроизведено сравнением пикселя (250,250,250), исправлены отдельные токены button_primary Kit. Тесты снова зелёные. Прогон workspace предстоит.

02–03 · 27.12, база dev c59c794 + Cargo workspace, CI, scripts и исходники. Кросс-clippy helper прошёл после исправления BOOL. Контракт API добавлен в CONTRACTS. Независимо готовится интеграционная проверка S3.

01 · `check-environment.py`: MSVC metadata и 2/2 Linux PASS, `cargo test --locked` 3/3 CLI, check MSVC PASS с предупреждениями неиспользуемых зависимостей заготовок. GPUI 0.3.0, Kit 1.1.0, отсутствуют в CLI. Появился пользовательский untracked opencode.json, не читать и не включать. После проверки MCP namespace отключён.

27.12.2026 · 00. Ведущий: Code Mode search github пуст, `opencode mcp list` без серверов, `gh auth status` нет входа. Origin beta-tank/launchy. Каталог: explore/main/pro/ultra доступны.

Повтор после подключения: MCP get_me beta-tank, list_branches и get_commit dev `c59c794b05b038b8932335287c3a75dc47062440`. В сессии доступ есть, в CLI по-прежнему нет. Git ls-remote 128. Actions read / logs / artifacts недоступны. main: Rust 1.101.0 + fmt/clippy/MSVC, UI pkg-config и шрифты доступны, Vulkan llvmpipe Mesa 25.0.7, 867 GiB свободно. Ведущий запустил check-environment.py. 01: новая локальная ветка на той же базе, изменён STATUS.

Для каждого этапа добавить: дата, состояние дерева/ревизия, исполнитель и границы, команды и число проверок, замечания ревью и исправления, ссылки на CI/артефакты, пропуски, следующий шаг. Не помещать секреты, личные пути, данные реальных профилей и идентификаторы устройств. Временные ID сессий держать в локальном контексте ведущего; для возобновления сохранять суть поручения.
