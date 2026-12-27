# Задание агенту, который готовит Linux-образ Launchy

**Можно передать этот файл отдельно вместе с [check-environment.py](check-environment.py).** Обновить рецепт сборки изолированного образа и проверить под обычным пользователем агента. Код приложения и разрешения GitHub не менять. Никаких токенов в Dockerfile, слоях, выводе проверки или репозитории.

## Что проверено 27.12.2026

| Область | Исходный образ | Вывод |
|---|---|---|
| Debian 13 trixie x86_64, ядро WSL2 | Доступно около 15.5 GiB RAM, 20 логических CPU, есть GCC/G++, Clang/LLD 19, CMake, pkg-config, Python 3, Git, gh | Для первой сборки графического стека использовать `-j 4`, debug info зависимостей можно отключить |
| Rust 1.99.1 minimal | Прошли `cargo test` на минимальной библиотеке и `cargo check --target x86_64-pc-windows-msvc` для неё. `cargo fmt` и `cargo clippy` не работают, несмотря на наличие rustup-прокси | Нужны оба компонента и новый toolchain |
| GPUI Kit 1.1.0 → GPUI 0.3.0 | На 1.99.1 ошибка E0658 в `gpui-macros`, `trim_prefix`. На временном 1.101.0 без dev-пакетов ошибка `yeslogic-fontconfig-sys`: нет `fontconfig.pc` | `trim_prefix` стабилен с [1.100.0](https://doc.rust-lang.org/stable/std/primitive.str.html#method.trim_prefix); проверенная здесь версия — **1.101.0** |
| Без монитора | Нет DISPLAY, Wayland-сессии, `/dev/dri` и Vulkan ICD. Есть Vulkan loader, DejaVu, часть runtime-библиотек. Через pkg-config не обнаружены fontconfig, freetype2, xkbcommon-x11, x11-xcb | Нужны dev-пакеты и программный Vulkan Mesa (Lavapipe) |
| Временная проверка | В отдельном `RUSTUP_HOME` и с распакованными в `/tmp/opencode` Debian-пакетами успешно прошёл [скрипт](check-environment.py): Windows metadata минимальной библиотеки, тест GPUI и реальная отрисовка текста в памяти через Mesa | 2 теста прошли без Xvfb и GPU. Это проверка стека, не приложения. Исходный образ не обновлялся |
| Windows | Rust target установлен для 1.99.1. Пробная линковка не нашла `link.exe`, с `lld-link` отсутствуют `kernel32.lib` и другие библиотеки SDK | Полная линковка, Windows-тесты и упаковка — на нативном runner |
| Сеть и доступ | Работали crates.io, static.rust-lang.org, deb.debian.org по HTTPS. `opencode mcp list`: нет серверов; каталог не содержал GitHub, `gh auth status` завершился с кодом 1 | Перепроверить на этапе [00](00-access.md); MCP настраивает владелец, независимо от образа |

## Что изменить

1. В образе Debian установить пакеты ниже с зависимостями. Если индекс пуст, обновить его при сборке. Использовать подписанные репозитории и HTTPS. Сохранить уже имеющиеся инструменты.

```sh
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates git curl python3 build-essential clang lld cmake pkg-config \
  libssl-dev libzstd-dev libfontconfig-dev libfreetype-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libx11-dev libx11-xcb-dev libxcb1-dev \
  libwayland-dev libasound2-dev fontconfig fonts-dejavu-core \
  libvulkan1 mesa-vulkan-drivers vulkan-tools
```

Это рекомендуемый набор с запасом для X11 и нативных зависимостей; не все пакеты доказанно необходимы. [Upstream Linux bootstrap](https://github.com/longbridge/gpui-kit/blob/69b14e8f8481e4e675b179c38dfff33e29b304f5/script/install-linux.sh) охватывает также другие примеры. Для Launchy не требуется WebKitGTK. Для Linux CI использовать совместимые имена пакетов выбранного Ubuntu-образа.

2. От имени пользователя, под которым работает агент, установить Rust для **того же** `RUSTUP_HOME`, что доступен в сессии. Переустановить Windows target именно для новой версии. Сохранить существующий toolchain, если нужен другим проектам.

```sh
rustup toolchain install 1.101.0 --profile minimal --component rustfmt,clippy --target x86_64-pc-windows-msvc
rustup default 1.101.0
rustup show
rustup component list --toolchain 1.101.0 --installed
rustup target list --toolchain 1.101.0 --installed
```

В общем образе достаточно установить 1.101.0 без смены глобального default: проект закрепит её в `rust-toolchain.toml`. Не использовать nightly или `RUSTC_BOOTSTRAP`. Для первого этапа не нужны Wine, MinGW, `cargo-xwin`, Windows SDK в контейнере, Docker-in-Docker, Xvfb или аппаратный GPU.

3. Дать обычному пользователю доступ к каталогу проекта, приватному runtime-каталогу (`XDG_RUNTIME_DIR` с правами 0700), `/tmp/opencode`, кэшам Cargo и Rustup. Предусмотреть ориентировочно 15–25 GiB для сборок и кэша. Если исполнение без сети — после появления `Cargo.lock` подготовить `cargo fetch --locked` и проверить сборки `--offline`. Доступ к GitHub MCP и права Actions не заменяют доступ Cargo к реестру.

## Приёмка образа

```sh
fc-match sans
vulkaninfo --summary
python3 plans/check-environment.py
```

При отсутствии дисплея у `vulkaninfo` допустимы предупреждения о surface; важен доступный CPU-адаптер. Если ICD не выбран, найти `lvp*json` в `/usr/share/vulkan/icd.d/` и задать путь в `VK_DRIVER_FILES` для проверки. Не привязываться к имени файла другой версии Mesa.

Скрипт создаёт временный Cargo-проект, разрешает зависимости через crates.io/кэш, убирает переменные дисплея только для дочерних процессов, проверяет инструменты, минимальный target MSVC и два Linux-теста. Не требует готового приложения. На холодном кэше сборка занимает время и несколько GiB. После этапа 01 главным критерием становятся L/G/V из [TESTS](TESTS.md) с проектным `Cargo.lock`. Вернуть ведущему версии, итог скрипта и первую содержательную причину каждого сбоя.
