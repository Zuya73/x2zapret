"""Import every original BAT strategy as literal argv; never execute batch files.

Run from the repository root. --check verifies the committed catalog is current.
The original scripts remain the source of truth; repeated options and ! are significant.
"""
import argparse
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
DESTINATION = ROOT / "resources/catalogs/strategies.json"


def default_youtube_ws(service):
    # Read the upstream default and its two argument fragments as text.
    modes = re.findall(r'^if not exist "%YoutubeWSFile%" set "YoutubeWSRequestedMode=([\w-]+)"$', service, re.M)
    if len(modes) != 1:
        raise ValueError('Expected a single default YouTube WS mode in service.bat.')
    mode = modes[0]
    if mode == 'disabled':
        return {'%YoutubeWSOptions%': '', '%YoutubeWSProfile%': ''}
    fragments = re.findall(rf'^call :youtube_ws_mode {re.escape(mode)} "([^"]+)"(?: "([^"]+)")?$', service, re.M)
    options = re.findall(r'^set "YoutubeWSOptions=(--.*)"$', service, re.M)
    profiles = re.findall(r'^set "YoutubeWSProfile=(--.*)"$', service, re.M)
    if len(fragments) != 1 or len(options) != 1 or len(profiles) != 1:
        raise ValueError('Unexpected default YouTube WS arguments in service.bat.')
    actions, extra = fragments[0]
    return {
        '%YoutubeWSOptions%': options[0].replace('..\\lua\\', '%LUA%') + (' ' + extra if extra else ''),
        '%YoutubeWSProfile%': profiles[0].replace('%YoutubeWSActions%', actions),
    }


def parse_profiles(files, service):
    profiles = []
    names = sorted(files, key=lambda name: (
        name != "general.bat",
        [int(x) if x.isdigit() else x for x in re.split(r"(\d+)", name)]))
    if not names:
        raise ValueError("No upstream profiles found")
    youtube_ws = default_youtube_ws(service) if any('%YoutubeWSOptions%' in text for text in files.values()) else {}
    for name in names:
        text = files[name]
        invocations = list(re.finditer(r'"%BIN%winws2?\.exe"', text))
        if len(invocations) != 1:
            raise ValueError(f"Expected a single engine invocation: {name}")
        command = text[invocations[0].end():].replace("^\n", " ").replace("^!", "!").strip()
        for variable, value in youtube_ws.items():
            command = command.replace(variable, value)
        token_pattern = r'(?:[^\s"]+|"[^"\n]*")+'
        tokens = re.findall(token_pattern, command)
        if re.sub(token_pattern, '', command).strip():
            raise ValueError(f"Unbalanced quotes in {name}")
        arguments = [x.replace('"', '').replace('%BIN%', '{BIN}').replace('%LUA%', '{BIN}').replace('%LISTS%', '{LISTS}')
                     .replace('%GameFilterTCP%', '{GAME_TCP}').replace('%GameFilterUDP%', '{GAME_UDP}')
                     for x in tokens]
        if any(re.search(r"%[^%]+%", x) for x in arguments):
            raise ValueError(f"Unsupported upstream variable in {name}; review the importer.")
        if not arguments or not all(x.startswith('--') for x in arguments):
            raise ValueError(f"Unsupported command syntax in {name}")
        stem = Path(name).stem
        identifier = 'general' if stem == 'general' else re.sub('[^a-z0-9]+', '-', stem.lower()).strip('-')
        profiles.append(dict(id=identifier, name=stem.replace('general', 'Основной', 1),
                             source=name,
                             description='Экспериментальный профиль. Если подключение нестабильно, попробуйте другой.' if '(EXP)' in name else
                             'Обрабатывает больше IP-адресов. Используйте, если другие профили не помогли, и проверьте обычные сайты.' if '(ALT5)' in name else
                             'Готовые настройки Flowseal. Автоподбор проверит, подходят ли они вашей сети.', arguments=arguments))
    if len({p["id"] for p in profiles}) != len(profiles):
        raise ValueError("Upstream profile names produce repeated IDs.")
    return profiles


def generate():
    folder = ROOT / "legacy/flowseal"
    service = folder / 'service.bat'
    return parse_profiles(
        {path.name: path.read_text(encoding='utf-8-sig') for path in folder.glob('general*.bat')},
        service.read_text(encoding='utf-8-sig') if service.is_file() else '',
    )


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--check', action='store_true')
    options = parser.parse_args()
    catalog = generate()
    if options.check:
        if json.loads(DESTINATION.read_text(encoding='utf-8')) != catalog:
            raise SystemExit('The strategy catalog differs from original BAT profiles; regenerate it.')
    else:
        DESTINATION.write_text(json.dumps(catalog, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    print(f'{len(catalog)} strategies verified')
