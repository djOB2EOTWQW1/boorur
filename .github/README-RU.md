<h1 align="center">Boorur - приложение для просмотра booru-сайтов</h1>

<p align="center">
  Десктопный клиент на Rust и Tauri 2.<br>
  Поиск артов по тегам, просмотр и скачивание оригиналов.
</p>

<p align="center"><a href="README.md">English</a> · Русский</p>

## Скриншоты

<img width="2560" height="1396" alt="image" src="https://github.com/user-attachments/assets/1a12a16b-16bb-4878-9b56-c8ca0db300fb" />


## Возможности

- Поиск по тегам с подсказками
- Просмотр арта рядом с результатами поиска
- Фильтры по рейтингу и чёрный список тегов
- Приватные вкладки и восстановление обычных вкладок при запуске
- Закладки и папки для избранного
- Общая очередь для всех вкладок и повтор неудачных загрузок
- Встроенный просмотрщик изображений, анимаций и видео
- Выбор темы и масштаба интерфейса

## Установка

[Скачать Boorur](https://github.com/djOB2EOTWQW1/boorur/releases)

- **Windows x64** — запустите `boorur_0.1.9_x64-setup.exe`. Для отдельного EXE нужен WebView2.
- **Ubuntu 24.04 / Debian 13** — `sudo apt install ./boorur_0.1.9_amd64.deb`
- **CachyOS** — `sudo pacman -U ./boorur-0.1.9-1-x86_64.pkg.tar.zst`
- **AppImage** — `chmod +x boorur_0.1.9_amd64.AppImage`, затем `./boorur_0.1.9_amd64.AppImage`.
- **Linux `.tar.gz`** — распакуйте архив и запустите `./boorur`. Зависимости указаны в README внутри архива.

Нашли ошибку? [Создайте issue](https://github.com/djOB2EOTWQW1/boorur/issues/new/choose) и укажите версию Boorur, систему и шаги, на которых возникла ошибка.

## Сборка из исходников

В Linux понадобятся Rust и Cargo, Node.js и npm, а также [зависимости Tauri 2](https://v2.tauri.app/start/prerequisites/#linux), включая WebKitGTK 4.1.

Из корня репозитория соберите приложение без установщика.

```sh
cd booru-gui
npm ci
npm run tauri build -- --no-bundle
cd ..
```

Готовое приложение можно запустить из корня репозитория.

```sh
./target/release/booru-gui
```

Для видео во встроенном плеере нужна библиотека `libmpv.so.2`. В обычных вкладках видео можно открыть и во внешнем плеере `mpv`, если он установлен.

## Разработка

Для разработки нужны те же [зависимости](#сборка-из-исходников). Команда `npm run tauri dev` запускает Boorur вместе с Vite.

```sh
cd booru-gui
npm ci
npm run tauri dev
```

## Модульная архитектура

Ядро отвечает за логику приложения. С сайтами работает `booru-api`, а с файлами и SQLite - `booru-storage`. Поэтому для тестов ядра не нужны ни сеть, ни база данных.

| Модуль | Назначение |
| --- | --- |
| [`booru-core`](../booru-core/) | Поиск, фильтрация, сессии вкладок и общая очередь загрузок |
| [`booru-api`](../booru-api/) | HTTP-клиенты и адаптеры для booru-сайтов |
| [`booru-storage`](../booru-storage/) | Метаданные в SQLite, настройки, дисковый кэш и скачанные файлы |
| [`booru-gui`](../booru-gui/) | Настольное приложение на Tauri 2, Svelte 5 и TypeScript |
| [`booru-cli`](../booru-cli/) | Командная строка и терминальный интерфейс для тестирования |

## Тесты

Из корня репозитория можно запустить тесты Rust и проверки интерфейса. По умолчанию `cargo test` проверяет только ядро, API, хранилище и CLI.

```sh
cargo test --locked
cd booru-gui
npm ci
npm run check
npm test
```

Для всех пакетов, включая Rust-код GUI, запустите `cargo test --workspace --locked` из корня репозитория. В Linux понадобятся зависимости Tauri.

## Лицензия

[GNU General Public License v3.0](../LICENSE)
