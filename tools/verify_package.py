"""Check a staged runtime or optional legacy distribution without starting the driver."""
import argparse
import hashlib
import json
from pathlib import Path
import re

USER_LISTS = {'list-general-user.txt', 'list-exclude-user.txt', 'ipset-exclude-user.txt', 'ipset-include-user.txt'}

def require(value, message):
    if not value:
        raise ValueError(message)

def verify(directory, legacy=False):
    directory = Path(directory)
    needed = ['README.md', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt']
    if legacy:
        needed += ['bin/winws2.exe', 'bin/WinDivert.dll', 'bin/WinDivert64.sys', 'bin/cygwin1.dll',
                   'lists/list-general.txt', 'lists/list-exclude.txt', 'lists/ipset-all.txt.backup',
                   'licenses/LGPL-3.0.txt']
        needed += ['service.bat', 'general.bat', 'utils/test zapret.ps1', 'utils/targets.txt',
                   'utils/check_updates.enabled', '.service/version.txt', '.service/hosts', '.service/ipset-service.txt']
        expected = len(list((Path(__file__).resolve().parents[1] / 'legacy/flowseal').glob('general*.bat')))
        require(len(list(directory.glob('general*.bat'))) == expected, 'Legacy bundle must contain every imported profile.')
        lua = (Path(__file__).resolve().parents[1] / 'vendor/zapret/bin').glob('*.lua')
        needed += ['lua/' + file.name for file in lua]
    else:
        needed += ['x2zapret-rust.exe', 'resources/branding/x2air.png', 'resources/branding/x2air-ink.png',
                   'vendor/diskspd/bin/diskspd.exe', 'vendor/diskspd/LICENSE.txt', 'vendor/zapret/licenses/LGPL-3.0.txt',
                   'vendor/zapret/bin/winws2.exe', 'vendor/zapret/bin/WinDivert.dll', 'vendor/zapret/bin/WinDivert64.sys',
                   'resources/catalogs/legacy-seed-hashes.json', 'resources/catalogs/targets.json']
        clients = {p.name for p in directory.iterdir() if p.suffix.lower() == '.exe'}
        require(clients == {'x2zapret-rust.exe'}, f'Unexpected desktop executables: {clients}')
        catalogs = directory / 'resources/catalogs'
        engine = directory / 'vendor/zapret'
        folders = {'BIN': engine / 'bin', 'LISTS': directory / 'resources/lists'}
        require(not any((folders['LISTS'] / name).exists() for name in USER_LISTS), 'Personal lists in package.')
        scripts = [p for p in directory.rglob('*') if p.suffix.lower() in {'.bat', '.ps1'}]
        require(not scripts, f'Runtime must not contain legacy scripts: {scripts}')
        require(not (directory / 'utils').exists() and not (directory / '.service').exists(), 'Runtime contains legacy folders.')
        catalog = json.loads((catalogs / 'strategies.json').read_text(encoding='utf-8-sig'))
        info = json.loads((catalogs / 'upstream-info.json').read_text(encoding='utf-8-sig'))
        require(len(catalog) == info['profileCount'] and len(catalog) > 0, 'Runtime profile count differs from its component version.')
        for strategy in catalog:
            for argument in strategy['arguments']:
                for folder, name in re.findall(r'\{(BIN|LISTS)\}([^\s"{}]+)', argument):
                    if folder == 'LISTS' and name in USER_LISTS:
                        continue
                    require(Path(name).name == name, f'Unexpected resource path: {name}')
                    require((folders[folder] / name).is_file(), f'Missing strategy resource: {name}')
        hashes = json.loads((engine / 'engine-manifest.json').read_text(encoding='utf-8-sig'))
        require(set(hashes) == {p.name for p in (engine / 'bin').iterdir() if p.is_file()}, 'Engine manifest does not cover the binary directory.')
        for name, expected in hashes.items():
            require(hashlib.sha256((engine / 'bin' / name).read_bytes()).hexdigest().lower() == expected.lower(), f'Invalid engine hash: {name}')
    for name in needed:
        require((directory / name).is_file(), f'Missing package file: {name}')
    print(f'Validated {"legacy" if legacy else "runtime"} package: {directory}')

if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('--legacy', action='store_true')
    args = parser.parse_args()
    try:
        verify(args.directory, args.legacy)
    except (OSError, ValueError, KeyError) as error:
        raise SystemExit(str(error)) from error
