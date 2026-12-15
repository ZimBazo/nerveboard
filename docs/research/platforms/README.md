# На каких платформах работает редактор Nervboard

[Выбор стека](../../stack.md) · [Модель документов и фигур](../collab/README.md) · Проверка от 15 декабря 2026 года

**На macOS, Linux, в Chromium и на эмуляторе Android 16 удалось ввести две независимые правки, объединить их и отменить только одну.** Для iPhone и iPad собраны исполняемый файл и отдельный пакет симулятора. На Windows проверка пока ограничена компиляцией Rust-кода без линковки интерфейса.

В [общем коде редактора](src/lib.rs) Алиса и Борис получают копии одного снимка `gpdoc`. У каждого своя история изменений и своя очередь исходящих сообщений. Пауза задерживает обмен между копиями в одном процессе. Перезапуск сбрасывает заметку. Для проверки работы двух устройств ещё нужны сетевой транспорт и постоянное хранилище.

## Результаты

| Платформа | Сборка интерфейса | Где запущено | Правки → слияние → отмена |
| --- | --- | --- | --- |
| macOS arm64 | Нативный бинарный файл | Apple M1 Pro, окно GPUI под управлением драйвера Kit | [Пройдено](screenshots/macos.png) |
| Linux x86_64, X11 | ELF, собран с Zig 0.15.2 и Linux sysroot | Debian 13 в Docker, Xvfb | [Пройдено](screenshots/linux-x11.png) |
| Linux x86_64, Wayland | Тот же ELF | Debian 13, Cage 0.2.0 поверх Xvfb, клиент без `DISPLAY` | [Пройдено](screenshots/linux-wayland.png) |
| Браузер, WebGPU | Wasm, `--release` | Chromium 152 и 160 на macOS | [Пройдено](screenshots/chromium-webgpu.png) |
| Браузер, WebGL2 | Тот же Wasm | Chromium 160 без `navigator.gpu`, ANGLE Metal | [Пройдено](screenshots/chromium-webgl2.png) |
| Android arm64 | Отладочный APK, подпись v2 и `zipalign` проверены | AOSP 16, API 36, эмулятор 37.2.13, Vulkan через SwiftShader | [Пройдено](screenshots/android.png) с [экранной клавиатурой](screenshots/android-keyboard.png) |
| iPhone и iPad arm64 | Mach-O для `aarch64-apple-ios`, UIKit и Metal | Устройства не проверялись | Не проверено |
| iOS Simulator arm64 | `Nervboard.app`, `Info.plist` и подпись проверены | В Xcode 27.0 был SDK, список доступных сред выполнения пуст | Не проверено |
| Windows x64 | `cargo check --target x86_64-pc-windows-msvc` | Для запуска нужен Windows с рабочими шейдерами D3D11 | Не проверено |

Снимки показывают три этапа одного запуска. На компьютере они расположены сверху вниз, на узком экране — слева направо. В разных запусках получались `12` и `21`. Обе вставки сделаны в одну позицию, их порядок определяет CRDT. В пределах каждого запуска порядок у участников совпал.

## Как повторить сценарий

1. Откройте свежую заметку и нажмите **Пауза обмена**. В очереди должно быть 0 изменений. Перевод фокуса между полями должен сохранить три абзаца.
2. Вставьте `1` перед первой буквой у Алисы. В том же месте у Бориса вставьте `2`. В очереди ожидаются две правки, в каждом поле видна только своя цифра.
3. Нажмите **Объединить правки**. Обе заметки должны начинаться одинаково, с `12В` или `21В`.
4. В поле Алисы нажмите `⌘Z` на Mac или `Ctrl+Z` в Linux. В нативной мобильной версии нажмите **Отменить** в заголовке Алисы, оставив курсор у Бориса. В обеих копиях должно остаться `2В`, остальной текст и разбивка на абзацы сохраняются.

## Сборка и запуск

Команды ниже выполняются из `docs/research/platforms`. В проверке использовались Rust 1.100.1, GPUI 0.3.0, GPUI Kit 1.0.0, `gpdoc` 0.4.0 и `y-octo` 0.4.3. Версии закреплены в `Cargo.lock`. Пути по умолчанию предполагают, что `CARGO_TARGET_DIR` не задан. Скрипты выводят путь к результату последней строкой.

### macOS и Linux

```sh
cargo run --locked
```

На macOS использован Xcode с Metal. Для сборки на Debian понадобятся компилятор C/C++, `pkg-config` и библиотеки разработки Fontconfig, FreeType, XCB, XKBCommon, XKBCommon-X11, Wayland и Vulkan. Для запуска нужен графический сеанс и доступный графический драйвер. В контейнере установлены Mesa 25.0.7 и шрифты DejaVu. Проверка через виртуальный дисплей не даёт оценки быстродействия физического GPU.

На Mac можно получить три снимка без управления системным курсором. [Драйвер Kit](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/kit/tests/driver_native.rs) открывает скрытое окно. В широком окне начальный фокус у Алисы.

```sh
mkdir -p target/screens
GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE=1024x700 cargo run --locked --features gpui-kit/driver <<'END'
windows
key tab
key tab
key enter
key tab
type 1
key tab
type 2
frame 3
screenshot target/screens/paused.png
key tab
key enter
frame 3
screenshot target/screens/merged.png
key tab
key cmd-z
frame 3
screenshot target/screens/undo.png
quit
END
```

В Linux запускали клиент через Xvfb и посылали клавиши с помощью `xdotool`. Для Wayland использовали вложенный композитор Cage. В журнале `WAYLAND_DEBUG=client` видны `xdg_toplevel.set_title` с названием окна и передача буферов через `wl_surface.attach`. Для ручного запуска в обычном сеансе можно явно выбрать протокол.

```sh
# В сеансе X11
env -u WAYLAND_DISPLAY cargo run --locked
# В сеансе Wayland
env -u DISPLAY cargo run --locked
```

### Браузер

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
bash build-web.sh
python3 -m http.server 45127 --bind 127.0.0.1 --directory target/web
```

- [Редактор](http://127.0.0.1:45127/) запускает два поля в одном canvas. При ширине меньше 720 логических пикселей поля располагаются друг под другом. Протестированы размеры 1000 × 700 и 320 × 800.
- [Проверка модели](http://127.0.0.1:45127/model.html) запускает [тот же Rust-код](../collab/src/main.rs), что и `cargo run --locked --manifest-path ../collab/Cargo.toml`. Проверяются повторная доставка, восстановление третьей копии, отмена, перенос секции по ID и изменения фигуры. При успехе `output` получает `data-state="ok"`.

На Wasm `gpdoc` зависит от `gpui-unofficial 1.29.1`. Локальный [web-compat](web-compat/src/lib.rs) повторно экспортирует официальный GPUI 0.3.0, чтобы Kit и редактор использовали общие типы. Браузер и Android получают встроенные начертания Noto Sans до инициализации Kit.

Редактор загружает `editor_bg.wasm` размером 25 801 213 байт (24,61 МиБ, при gzip уровня 6 — 7,53 МиБ). Модуль проверок загружается только на `model.html`. Встроенный HTTP-сервер Python отдаёт файлы без gzip. Для поставки полезно включить сжатие на прокси.

В Chromium 160 с `navigator.gpu` выбран `GPUCanvasContext` на Metal. В отдельном контексте Playwright до загрузки страницы скрыли `navigator.gpu`. GPUI [переключился на WebGL2](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_web/src/platform.rs#L250-L268), получен `WebGL2RenderingContext`. Обе проверки выполнены с однопоточным `single_threaded_web()` без COOP/COEP. Для многопоточной сборки потребуется изоляция источника. Safari, Firefox, браузеры телефонов и установка PWA ещё не проверялись.

### Android

У [официального GPUI 0.3.0](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform/src/gpui_platform.rs#L61-L82) отсутствует конструктор платформы Android. [Отдельный Cargo workspace](android/Cargo.toml) использует [pgpui-platform-android 0.3.0-pled.2](https://github.com/tridtsatx/pgpui/tree/d7d2171815432f78a69e7899ccc296265662659c/crates/gpui_platform_android) с GameActivity 4.4.0. Через [android/compat](android/compat/src/lib.rs) Kit, редактор и Android используют одну копию `pgpui`. Форк развивается независимо от GPUI.

Сборка проверена на macOS с JDK 25, Gradle 9.6.0, Android Gradle Plugin 9.5.1, Android SDK Platform 37.0, Build Tools 36.0.0 и NDK r27d. Задайте `ANDROID_HOME` и `ANDROID_NDK_HOME` для своей установки. Для Gradle вне `PATH` укажите в `GRADLE` путь к исполняемому файлу. Скрипт собирает `arm64-v8a`, `minSdk=28`, `targetSdk=36`.

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME="$HOME/Library/Android/sdk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.3.13750724"
bash android/build.sh
```

Для теста выберите запущенный эмулятор arm64 в `adb devices` и укажите его серийный номер. При подключённой аппаратной клавиатуре включите в эмуляторе показ экранной клавиатуры.

```sh
adb="$ANDROID_HOME/platform-tools/adb"
"$adb" devices
serial=emulator-5554
apk=android/target/apk/build/outputs/apk/debug/nervboard-probe-debug.apk
"$adb" -s "$serial" install -r "$apk"
"$adb" -s "$serial" shell am start -W -n dev.nervboard.probe/.MainActivity
```

**Что пришлось исправить на AOSP 16**

- GPUI прекращал запуск при выборе шрифта. В [инициализации](src/lib.rs) Noto Sans регистрируется до `gpui_kit::init`.
- Драйвер `vulkan.ranchu.so` завершал процесс в `vk_common_SetDebugUtilsObjectNameEXT`. Для `wgpu-types` в отладочном профиле Android отключены `debug-assertions`, которые включают [отладочные флаги Vulkan](https://docs.rs/wgpu-types/31.0.1/wgpu_types/struct.InstanceFlags.html). Проверки переполнения оставлены включёнными.
- При фокусе GameTextInput убирал переводы строк. [MainActivity](android/src/main/java/dev/nervboard/probe/MainActivity.java) включает многострочный ввод. Печатные клавиши, которые AOSP LatinIME передаёт как `KeyEvent`, проходят через `commitText`. Так ввод одной цифры не создаёт лишнего шага отмены.
- При переходе к другому участнику [редактор](src/lib.rs) обновляет текст и позицию курсора для клавиатуры. Проверены переключение между полями, закрытие клавиатуры системной кнопкой и повторный ввод после её открытия.

На физическом устройстве стоит проверить ввод с длительной композицией, замену выделения, длинные документы, поворот, переход в фон и возврат. Отдельно нужны замеры на мобильном GPU. Результат эмулятора относится к AOSP LatinIME и программному рендерингу.

### iPhone и iPad

Требуются macOS, Xcode и для указанных команд симулятора — Apple Silicon. [Сборка симулятора](ios/build-simulator.sh) использует [схему запуска GPUI](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_platform_ios/examples/ios) и указывает в [Info.plist](ios/Info.plist) семейства iPhone и iPad. `vtool` подтвердил разные платформы `IOS` и `IOSSIMULATOR`, минимальную версию 15.0 и SDK 27.0.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo build --locked --target aarch64-apple-ios
bash ios/build-simulator.sh
xcrun simctl list runtimes
xcrun simctl list devices available
```

Когда установлена среда выполнения и в Simulator загружен один симулятор, можно повторить сценарий на iPhone, затем на iPad.

```sh
xcrun simctl install booted target/aarch64-apple-ios-sim/debug/Nervboard.app
xcrun simctl launch booted dev.nervboard.probe
```

Для физического устройства требуется отдельно упаковать и подписать приложение. На iOS остаются вопросы к [обработчику ввода gpdoc](https://docs.rs/crate/gpdoc/0.4.0/source/src/view/input.rs). Особенно важны нативное выделение, координаты в UTF-16 и клавиатура. Apple Pencil потребует проверки на iPad.

### Windows

С macOS прошла проверка с `llvm-rc` из LLVM-MinGW и `CC_x86_64_pc_windows_msvc=x86_64-w64-mingw32-clang`. У [скрипта сборки D3D11](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui_renderer_d3d11/build.rs#L26-L91) есть специальный путь для отладки вне Windows. На стенде получены все 16 файлов `.cso` нулевой длины. С такими файлами окно D3D11 создать нельзя.

Для полной проверки запустите в Developer PowerShell на Windows x64 с MSVC и Windows SDK, содержащим `fxc.exe`.

```powershell
rustup target add x86_64-pc-windows-msvc
cargo run --locked --manifest-path ../collab/Cargo.toml
cargo run --locked --release --target x86_64-pc-windows-msvc
```

Если SDK установлен нестандартно, `GPUI_FXC_PATH` задаёт путь к `fxc.exe`. При кросс-сборке `GPUI_SHADERS_DIR` должен содержать шейдеры из Windows-сборки с совпадающим `shaders.hlsl`. После открытия окна нужно проверить отрисовку кириллицы, фокус, слияние и `Ctrl+Z`.

## Проверка общей модели

`cargo check` для [эксперимента без UI](../collab/README.md) прошёл на всех семи целях ниже. Запуск проверок подтверждён на macOS и в Chromium. Для повторения установите нужные цели через `rustup target add`.

```sh
cargo check --locked --manifest-path ../collab/Cargo.toml \
  --target aarch64-apple-darwin --target x86_64-unknown-linux-gnu \
  --target x86_64-pc-windows-msvc --target wasm32-unknown-unknown \
  --target aarch64-apple-ios --target aarch64-apple-ios-sim \
  --target aarch64-linux-android
```
