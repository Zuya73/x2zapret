# Сборка X2AIR для Windows x64

Клиент разрабатывается в `rust/`. Установщик и ZIP доступны со [страницы проекта](../README.md). Для сборки скачайте репозиторий целиком. В соседних каталогах лежат логотипы, профили, лицензии и программы для диагностики.

## Проверки из корня репозитория

Понадобятся Git, Python 3.11 или новее и Rust stable с rustfmt и Clippy. В Linux можно выполнить эти проверки без запуска Windows.

```sh
python tools/verify_repository.py
python tools/verify_upstream.py
python tools/import_flowseal_strategies.py --check
python tools/generate_engine_manifest.py --check
python tools/verify_diskspd.py
python -m unittest discover -s tools
cargo fmt --manifest-path rust/Cargo.toml --all -- --check
cargo clippy --manifest-path rust/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path rust/Cargo.toml --locked --release
```

## Установщик и ZIP для Windows

На Windows установите MSVC, Windows SDK, PowerShell 7 и цель Rust `x86_64-pc-windows-msvc`. Используйте чистую рабочую копию. Выполните [команды сборки](../rust/README.md#сборка). Компилятор ресурсов берёт значок из `resources/branding/app.ico`.

Сценарий `rust/package.ps1` создаёт архив, распаковывает его, проверяет комплектность, логотипы и зависимости EXE и запускает самопроверку в отдельной папке. Затем сценарий задаёт `X2_PAYLOAD_DIR` и собирает `x2setup` со встроенными файлами. Без этого шага сборка Cargo не содержит комплекта установки. В CI на чистом профиле запускаются установка в папку с кириллицей, проверка ярлыков, повторная установка, имитация сбоя, восстановление и удаление с сохранением пользовательских файлов. Итоговые EXE, ZIP, `SHA256SUMS.txt`, снимки экрана и `smoke.json` находятся в `artifacts/publish/`. [Описание проверок и их ограничений](../rust/parity-client.md).

## Публикация

1. Для нового выпуска задайте свободную версию в `rust/Cargo.toml`, обновите запись клиента в `rust/Cargo.lock` и заголовок с описанием в `rust/RELEASE.md`.
2. Выполните проверки. После отправки в `main` [Rust desktop](../.github/workflows/rust-desktop.yml) собирает выпуск для Windows. После успешной проверки публикуется предварительная версия с тегом `rust-v<версия>`. Существующий тег повторно не используется.
3. Проверьте вложения выпуска и обновите ссылку для скачивания в README. В приложении предварительные выпуски доступны через бета-канал.

Запросы на слияние и проверки [обновлений Flowseal](UPSTREAM.md) проходят без публикации. Подписывать или переименовывать ZIP после публикации нельзя без повторной сверки размера и SHA-256 в клиенте.
