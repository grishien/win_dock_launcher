# slidedock: выезжающий лаунчер для Windows 11

## Цель
Панель у правого края экрана. Перетащил файл, появилась иконка, клик запускает.

## Стек
- Rust stable >= 1.85, MSVC toolchain (нужны Visual Studio Build Tools, C++).
- `windows = "0.101"`, `serde` (derive), `serde_json`. GUI-фреймворки не подключать.
- Сигнатуры `windows` меняются между версиями: сверяться с документацией 0.101 и компилятором.
- Features включать по мере нужды: UI_Shell, UI_Shell_Common, UI_WindowsAndMessaging, UI_Input_KeyboardAndMouse, UI_HiDpi, Graphics_Gdi, System_Com, System_LibraryLoader, System_Threading, Security (все с префиксом `Win32_`).

## Структура
- `src/main.rs`: окно, message loop, отрисовка, ввод
- `src/shell.rs`: иконки, запуск
- `src/config.rs`: JSON

## Правила
- Этапы по порядку. После каждого `cargo build --release` без ошибок.
- Тест один: round-trip конфига. UI проверяется руками по критерию этапа.
- Ничего сверх описанного.

## Этап 1. Окно и выезд
- `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` до создания окна.
- Окно `WS_POPUP`, `WS_EX_TOOLWINDOW | WS_EX_TOPMOST`, ширина 72 px * DPI, высота рабочей области основного монитора.
- `SetTimer` 100 мс + `GetCursorPos`: курсор у правого края 200 мс, показать; курсор вне панели 500 мс, скрыть.
- Анимация не нужна: `ShowWindow`.
- Хоткей Ctrl+Alt+Space (`RegisterHotKey`), при ошибке регистрации `MessageBoxW`. Показанная хоткеем панель не скрывается, пока курсор в неё не зашёл и не вышел; повторный хоткей скрывает.
- Второй экземпляр не запускать (`CreateMutexW`).

**Готово:** панель выезжает и прячется.

## Этап 2. Добавление и хранение
- `DragAcceptFiles`, `WM_DROPFILES`, `DragQueryFileW`, `DragFinish`.
- Пока перетаскивают файл к краю (кнопка мыши зажата), панель должна открыться и не прятаться.
- Конфиг `%APPDATA%\slidedock\config.json`: `[{"path": "...", "args": ""}]`.
- Запись через временный файл и rename. Битый JSON не перезаписывать: показать ошибку и выйти.

**Готово:** перетащенный файл сохраняется после перезапуска.

## Этап 3. Иконки и запуск
- `CoInitializeEx(COINIT_APARTMENTTHREADED)`.
- `SHCreateItemFromParsingName` -> `IShellItemImageFactory::GetImage` (48 px * DPI).
- Отрисовка `AlphaBlend`, двойная буферизация. Иконки кэшировать, HBITMAP освобождать.
- Имя файла показывать тултипом или подписью под иконкой (что проще).
- Клик: `ShellExecuteW`, рабочая папка равна папке файла.
- `.ps1`: запускать `powershell.exe -NoProfile -ExecutionPolicy Bypass -File "<path>"`, иначе файл не выполнится, а откроется в редакторе.
- Ошибку запуска показывать `MessageBoxW`.

**Готово:** .exe, .lnk, .bat, .ps1 запускаются с иконками.

## Этап 4. Управление
- Правый клик по иконке: меню «Удалить», «Открыть папку», «Выход».
- Колесо мыши: прокрутка, если иконки не помещаются.
- `#![windows_subsystem = "windows"]` (без консоли).
- В `Cargo.toml`: `lto = true`, `strip = true`, `panic = "abort"`, `opt-level = "z"`.
- README: автозапуск через ярлык в `shell:startup`.

**Готово:** MVP. Замерить RAM и CPU в простое в диспетчере задач и записать в README.

## Ограничения
- Не запускать от администратора: перетаскивание из обычного проводника перестанет работать.
- Только основной монитор. Если справа стоит второй, курсор проскакивает край: пользоваться хоткеем.

## Не входит в MVP
Анимации, группы, настройки в UI, выбор края, трей, перестановка иконок.