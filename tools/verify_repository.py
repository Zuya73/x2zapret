"""Check the tracked Windows client, packaging inputs and Rust release metadata."""
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def verify():
    tracked = set(subprocess.check_output(
        ['git', 'ls-files', '-z'], cwd=ROOT
    ).decode('utf-8').rstrip('\0').split('\0'))
    # Check versioned inputs, ignoring any local build output from earlier checkouts.
    unsupported = sorted(name for name in tracked if
                         name.lower().endswith(('.cs', '.csproj', '.sln', '.slnx', '.xaml'))
                         or name in ('Directory.Build.props', 'global.json', 'x2zapret.exe'))
    if unsupported:
        raise ValueError(f'Unexpected desktop project files: {unsupported}')
    for name in [
        'rust/Cargo.toml', 'rust/Cargo.lock', 'rust/build.rs', 'rust/app.rc',
        'rust/setup/main.rs', 'rust/setup/engine.rs', 'rust/setup/integration.rs',
        'rust/setup/wizard/mod.rs', 'rust/setup/wizard/paint.rs', 'rust/setup/lifecycle.rs',
        'rust/setup/pack.rs', 'rust/src/main.rs', 'rust/src/lib.rs', 'rust/tests/catalog_parity.rs',
        'rust/package.ps1', 'rust/RELEASE.md', 'rust/README.md',
        'resources/branding/app.ico', 'resources/branding/x2air.png',
        'resources/branding/x2air-ink.png', 'resources/catalogs/strategies.json',
        'resources/catalogs/targets.json', 'resources/catalogs/legacy-seed-hashes.json',
        'docs/THIRD-PARTY-NOTICES.txt', 'LICENSE.txt', '.github/workflows/rust-desktop.yml',
    ]:
        if name not in tracked or not (ROOT / name).is_file():
            raise ValueError(f'Missing client input: {name}')
    manifest = (ROOT / 'rust/Cargo.toml').read_text(encoding='utf-8')
    version = re.search(r'^version = "([0-9]+\.[0-9]+\.[0-9]+)"$', manifest, re.M)
    if not version:
        raise ValueError('Missing release version in Cargo.toml.')
    version = version.group(1)
    lock = (ROOT / 'rust/Cargo.lock').read_text(encoding='utf-8')
    if f'name = "x2zapret-rust"\nversion = "{version}"' not in lock:
        raise ValueError('Cargo.lock is out of sync.')
    notes = (ROOT / 'rust/RELEASE.md').read_text(encoding='utf-8')
    if version not in notes.splitlines()[0].split():
        raise ValueError('Update the release notes for this client version.')
    for file in (ROOT / 'resources/catalogs').glob('*.json'):
        json.loads(file.read_text(encoding='utf-8-sig'))
    print(f'Verified Rust client {version}, metadata and packaging inputs.')


if __name__ == '__main__':
    verify()
