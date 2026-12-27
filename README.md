<p align="center">
  <img src="docs/images/x2zapret-banner.svg" alt="x2zapret для Windows 10 и 11 x64" width="100%">
</p>

# x2zapret

**x2zapret** — приложение на Rust для Windows 10 и 11 x64. Подбирает профиль подключения для Discord и YouTube, запускает локальный прокси для Telegram Desktop и помогает найти причины проблем с сетью и компьютером. В **X2 Tools** собраны 45 разделов в десяти категориях.

**[Установщик для Windows x64 · 0.11.4](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/x2zapret-Setup-0.11.4-x64.exe)** · [Переносимая версия ZIP](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/x2zapret-rust-0.11.4-win-x64.zip) · [SHA-256](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/SHA256SUMS.txt)

[Что нового](https://github.com/Zuya73/x2zapret/releases/tag/rust-v0.11.4) · [Руководство](docs/USER-GUIDE.md) · [Сообщить об ошибке](https://github.com/Zuya73/x2zapret/issues/new?template=bug_report.yml)

## Установка

**Через мастер**. Запустите установщик, выберите папку и ярлыки. Все файлы уже внутри EXE. Для обновления закройте x2zapret через значок рядом с часами и запустите новую версию установщика. В «Центре обновлений» для предварительных выпусков выберите бета-канал.

**Переход со старой версии**. Если клиент был установлен в `C:\Program Files\x2zapret`, закройте его через значок рядом с часами. Мастер предложит открыть список приложений Windows для удаления прежнего x2zapret. [Как сохранить настройки и списки](docs/USER-GUIDE.md).

**Без установки**. Распакуйте весь ZIP в отдельную папку, оставьте рядом `resources` и `vendor` и запустите `x2zapret-rust.exe`. При переходе между установками сначала отключите автозапуск и фоновое подключение в предыдущей копии.

<details>
<summary>Как выглядит установщик</summary>

![Мастер x2zapret](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Setup.png)

</details>

## Первый запуск

Для подключения нужны права администратора. В «Автоподборе» запустите быструю проверку, подтвердите подходящий профиль и проверьте связь в самом сервисе. Для [Telegram Desktop](docs/USER-GUIDE.md#telegram-desktop) используйте TG WS Proxy.

Настройки, списки и отчёты хранятся в `%LocalAppData%\x2zapret\rust`. При первом запуске клиент копирует доступные настройки и списки из `%ProgramData%\Z-zapret`. Для постоянного подключения откройте «Диагностику» и включите службу Windows.

## X2 Tools

**Ctrl + J** открывает все категории из любого раздела. **Ctrl + K** ищет по названию и ключевым словам, учитывает опечатки и раскладку. **Ctrl + D** меняет избранное, **Ctrl + 1 … 9** открывает закреплённые инструменты. В каталоге можно переключаться между списком и плитками. [Все сочетания клавиш](rust/README.md#навигация-в-x2-tools).

![Каталог X2 Tools в режиме плиток](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Tools-grid.png)

| Что хотите проверить | С чего начать |
| --- | --- |
| Пропадает связь или растёт пинг | «Диагностика сети и DNS», «Стабильность и джиттер», «Состояние Wi-Fi» |
| Игра зависает или вылетает | Включите «Регистратор фризов и вылетов» перед игрой. Он хранит последние пять минут измерений. Для анализа кадров можно добавить CSV PresentMon |
| Компьютер шумит в простое | Откройте «Экспресс-диагностику ПК» и «Поиск признаков майнинга». Высокая нагрузка процесса сама по себе не доказывает заражение |
| Процессор или память работают нестабильно | В «Нагрузочных тестах CPU и RAM» выберите режим процессора или программу для DDR3, DDR4, DDR5. Можно импортировать порядок шагов из CFG TestMem5 |
| Появляются артефакты на экране | В «Проверке видеокарты GPU» доступны вычисления, тест VRAM и 3D-сцена Flux |
| Медленно работает накопитель | Проверьте SMART, скорость чтения и записи, целостность временного файла и занятое место |
| Нужна помощь с Windows | Проверьте драйверы и автозагрузку, откройте «Восстановление Windows» или сохраните отчёт для поддержки |

**Остановка нагрузки** — кнопка «Стоп» или **Esc** в окне программы. Первое расхождение по умолчанию останавливает тест. Чтобы собрать несколько ошибок, отключите «Стоп при ошибке». Без доступного датчика короткий тест может идти без контроля нагрева. Режим «Строгий °C» запрещает такой запуск.

[Как проверить ПК](docs/PC-DIAGNOSTICS.md) · [Параметры нагрузочных тестов](rust/README.md#нагрузочные-тесты-и-диагностика) · [Сравнение результатов](rust/README.md#история-и-расследование-сбоев)

<details>
<summary>Снимки интерфейса и отчёт самопроверки</summary>

[Обзор](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Home-dark.png) · [X2 Tools](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Tools-light.png) · [Плитки](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Tools-grid.png) · [Поиск](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Tools-search.png) · [Переход между результатами](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Tools-switch.png) · [Автоподбор](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Tests-light.png) · [Настройки](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Settings-dark.png) · [CPU и память](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/loadtest-light.png) · [GPU](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/gpu-test-dark.png) · [3D · Flux](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/Flux-3D.png) · [Нагрузка процессов](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/miner-dark.png) · [Регистратор](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/timeline-dark.png) · [История](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/bench-light.png) · [Проверка ПК](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/health-dark.png) · [Результаты проверки архива](https://github.com/Zuya73/x2zapret/releases/download/rust-v0.11.4/smoke.json)

</details>

## Разработка

В `main` поддерживается один клиент на **Rust**. Интерфейс работает через Win32 и GDI+, графические тесты используют Direct3D 11. Для некоторых системных проверок нужны Windows PowerShell и WMI. Сетевой движок, драйвер WinDivert и DiskSpd поставляются отдельными файлами.

| Каталог | Назначение |
| --- | --- |
| `rust/setup` | Окно мастера, установка, проверка и откат файлов, ярлыки и удаление |
| `rust/src/desktop` | Окно, отрисовка, навигация и проверка интерфейса |
| `rust/src/connection` | Профили, автоподбор и служба подключения |
| `rust/src/system`, `rust/src/live` | Windows, накопители, сеть и периферия |
| `rust/src/loadtest`, `rust/src/gpu` | Нагрузка, контроль ошибок и остановка |
| `rust/src/maintenance` | Обновления, резервные копии и восстановление |
| `rust/tests` | Совместимость каталога и интеграционные проверки |

[Сборка и тесты](docs/BUILD.md) · [Архитектура](docs/STRUCTURE.md) · [Проверки Windows](rust/parity-client.md) · [GitHub Actions](https://github.com/Zuya73/x2zapret/actions/workflows/rust-desktop.yml) · [Обновление Flowseal](docs/UPSTREAM.md)

## Благодарности и лицензии

- [bol-van/zapret2](https://github.com/bol-van/zapret2) — сетевой движок.
- [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) — исходные профили и инструменты.
- [Flowseal/tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy) — отдельный прокси для Telegram Desktop.
- [Microsoft DiskSpd](https://github.com/microsoft/diskspd) — проверка накопителей.
- [WinDivert](https://github.com/basil00/WinDivert) — сетевой драйвер.
- [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) — аппаратные датчики.

x2zapret — самостоятельное приложение от **Zuya**, не официальный выпуск Flowseal. Условия распространения и лицензии компонентов приведены в [LICENSE.txt](LICENSE.txt) и [THIRD-PARTY-NOTICES.txt](docs/THIRD-PARTY-NOTICES.txt).

---

<p align="center">
  <b>x2zapret · by Zuya</b><br>
  <a href="https://github.com/Zuya73/x2zapret/releases">Релизы</a> · <a href="https://github.com/Zuya73/x2zapret/issues">Обратная связь</a>
</p>
