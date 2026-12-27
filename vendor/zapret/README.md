# Файлы zapret и Flowseal

В `bin/` находятся файлы движка zapret2, его Lua-скрипты, драйвер WinDivert, среда Cygwin и служебные пакеты. Они перенесены из тега Flowseal 2.0.0. Лицензии находятся в `licenses/`.

- [Исходный комплект Flowseal](https://github.com/Flowseal/zapret-discord-youtube)
- [Исходники zapret2](https://github.com/bol-van/zapret2)
- [Комплект zapret для Windows](https://github.com/bol-van/zapret-win-bundle)
- [Источники и лицензии в проекте](../../docs/THIRD-PARTY-NOTICES.txt)

Код клиента находится в `rust/src`, стандартные списки — в `resources/lists`. При сборке готовые файлы сохраняются в `vendor/zapret/bin` пакета. Их контрольные суммы записываются в отдельный список и проверяются перед использованием.

Точная версия, исходный коммит и сведения о файлах находятся в `upstream.lock.json`. Перенос новой версии выполняет `tools/sync_flowseal.py`. Порядок описан в [инструкции по обновлению Flowseal](../../docs/UPSTREAM.md).
