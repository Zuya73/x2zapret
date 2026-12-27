import hashlib
import json
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch as mock
import import_flowseal_strategies as importer
import sync_flowseal as sync

class FlowsealSyncTests(unittest.TestCase):
    def test_upstream_code_and_workflows_cannot_replace_the_app(self):
        self.assertIsNone(sync.destination('.github/workflows/release.yml'))
        self.assertIsNone(sync.destination('rust/src/main.rs'))
        self.assertEqual(sync.destination('bin/winws.exe'), 'vendor/zapret/bin/winws.exe')
        self.assertEqual(sync.destination('lua/blobs.lua'), 'vendor/zapret/bin/blobs.lua')
        self.assertEqual(sync.destination('lists/list-general.txt'), 'resources/lists/list-general.txt')
        self.assertIsNone(sync.destination('lists/list-general-user.txt'))
        for path in ['../src/a', '/absolute', 'bin/../escape', 'bin/nested/a', 'lua/nested/a.lua', 'lua/program.exe']:
            with self.assertRaises(ValueError): sync.destination(path)

    def test_compatibility_overrides_are_idempotent_and_fail_on_unexpected_source(self):
        rules = [dict(source='a.ps1', replacements=[dict(before='old', after='new')])]
        self.assertEqual(sync.patch('a.ps1', b'old', rules), b'new')
        self.assertEqual(sync.patch('a.ps1', b'new', rules), b'new')
        with self.assertRaises(ValueError): sync.patch('a.ps1', b'unknown', rules)

    def test_legacy_seed_fingerprints_match_the_original_shipped_lists(self):
        root = Path(__file__).resolve().parents[1]
        hashes = json.loads((root / 'resources/catalogs/legacy-seed-hashes.json').read_text())
        # Freeze the 0.2.4 fingerprints even after upstream changes the bundled lists.
        self.assertEqual(hashlib.sha256(json.dumps(hashes, sort_keys=True).encode()).hexdigest(),
                         'b138595bb7dab1b09b0d06456e080abd5a5174f3b6f4dcfa975cfa4999613cd9')

    def test_winws2_import_keeps_lua_paths_and_expands_the_default_mode(self):
        files = {'general.bat': '\n'.join([
            '"%BIN%winws2.exe" %YoutubeWSOptions% ^',
            '--lua-init=@"%LUA%blobs.lua" ^',
            '%YoutubeWSProfile% ^',
            '--name="Domain Quic"',
        ])}
        service = '\n'.join([
            'if not exist "%YoutubeWSFile%" set "YoutubeWSRequestedMode=ws-default"',
            'call :youtube_ws_mode ws-default "--action=custom" "--test"',
            'set "YoutubeWSOptions=--lua-init=@"..\\lua\\example.lua""',
            'set "YoutubeWSProfile=--name=Extra %YoutubeWSActions% --new"',
        ])
        self.assertEqual(importer.parse_profiles(files, service)[0]['arguments'], [
            '--lua-init=@{BIN}example.lua', '--test', '--lua-init=@{BIN}blobs.lua',
            '--name=Extra', '--action=custom', '--new', '--name=Domain Quic',
        ])

    def profiles(self, names, variable='%GameFilterTCP%'):
        directory = tempfile.TemporaryDirectory()
        root = Path(directory.name)
        folder = root / 'legacy/flowseal'
        folder.mkdir(parents=True)
        for name in names:
            (folder / name).write_text('@echo off\n' + '"%BIN%winws.exe" --wf-tcp=80,' + variable +
                ' --hostlist="%LISTS%list-general.txt" --dpi-desync-fake-tls=!\n', encoding='utf-8')
        return directory, root

    def test_new_profile_counts_are_imported_without_executing_batch_files(self):
        directory, root = self.profiles(['general.bat'] + [f'general (ALT{i}).bat' for i in range(1, 26)])
        with directory, mock.object(importer, 'ROOT', root):
            profiles = importer.generate()
            self.assertEqual(len(profiles), 26)
            self.assertEqual(profiles[0]['id'], 'general')
            self.assertIn('--dpi-desync-fake-tls=!', profiles[0]['arguments'])
            self.assertIn('--wf-tcp=80,{GAME_TCP}', profiles[0]['arguments'])

    def test_repeated_options_and_literal_exclamation_are_retained(self):
        directory, root = self.profiles(['general.bat'])
        path = root / 'legacy/flowseal/general.bat'
        path.write_text(path.read_text().replace('--dpi-desync-fake-tls=!', '--dpi-desync-fake-tls=! --dpi-desync-fake-tls={BIN}a.bin --dpi-desync-fake-tls={BIN}b.bin'))
        with directory, mock.object(importer, 'ROOT', root):
            args = importer.generate()[0]['arguments']
            self.assertEqual(sum(arg.startswith('--dpi-desync-fake-tls=') for arg in args), 3)

    def test_unknown_upstream_variables_require_review(self):
        directory, root = self.profiles(['general.bat'], '%NEW_VARIABLE%')
        with directory, mock.object(importer, 'ROOT', root):
            with self.assertRaises(ValueError): importer.generate()

    def test_repeated_normalized_ids_are_rejected(self):
        directory, root = self.profiles(['general.bat', 'general (A+B).bat', 'general (A B).bat'])
        with directory, mock.object(importer, 'ROOT', root):
            with self.assertRaises(ValueError): importer.generate()

    def package(self, root, pinned='0.10.0'):
        rust = root / 'rust'
        rust.mkdir()
        (rust / 'Cargo.toml').write_text(
            '[package]\nname = "x2zapret-rust"\nversion = "0.10.0"\n'
            '[dependencies]\nexample = "0.10.0"\n', encoding='utf-8')
        (rust / 'Cargo.lock').write_text(
            'version = 4\n\n[[package]]\nname = "example"\nversion = "0.10.0"\n'
            'source = "registry+https://example.org"\n\n'
            f'[[package]]\nname = "x2zapret-rust"\nversion = "{pinned}"\n'
            'dependencies = [\n "example",\n]\n', encoding='utf-8')
        return rust

    def test_release_plan_skips_published_tags_and_preserves_dependency_versions(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            rust = self.package(root)
            tags = b'rust-v0.10.1\nrust-v0.10.2\nrust-v0.10.4-rc1\n'
            with mock.object(sync, 'ROOT', root), mock.object(sync, 'git', return_value=tags) as git:
                plan = sync.release_files('2.0.1')
            git.assert_called_once_with('tag', '--list', 'rust-v0.10.*')
            manifest = tomllib.loads(plan[rust / 'Cargo.toml'])
            lock = tomllib.loads(plan[rust / 'Cargo.lock'])
            self.assertEqual(manifest['package']['version'], '0.10.3')
            self.assertEqual(manifest['dependencies']['example'], '0.10.0')
            self.assertEqual([p['version'] for p in lock['package']], ['0.10.0', '0.10.3'])
            self.assertIn('x2zapret 0.10.3', plan[rust / 'RELEASE.md'])
            self.assertIn('Flowseal 2.0.1', plan[rust / 'RELEASE.md'])
            self.assertFalse((rust / 'RELEASE.md').exists())

    def test_release_plan_fails_closed_if_lock_is_out_of_sync(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            rust = self.package(root, pinned='0.9.0')
            with mock.object(sync, 'ROOT', root), mock.object(sync, 'git', return_value=b''):
                with self.assertRaisesRegex(ValueError, 'Cargo.lock'):
                    sync.release_files('2.0.1')
            self.assertIn('version = "0.10.0"', (rust / 'Cargo.toml').read_text())
            self.assertFalse((rust / 'RELEASE.md').exists())

    def test_update_uses_only_managed_resources_and_one_patch_per_change(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            rust = self.package(root)
            vendor = root / 'vendor/zapret'
            vendor.mkdir(parents=True)
            (vendor / 'README.md').write_text('Flowseal 2.0.0')
            lock = vendor / 'upstream.lock.json'
            lock.write_text(json.dumps(dict(version='2.0.0', commit='a' * 40, files=[])))
            pin = dict(version='2.0.1', repository=sync.REPOSITORY, commit='b' * 40, profileCount=1, files=[])
            data = {}
            for name in ['general.bat', 'service.bat']:
                path = sync.destination(name)
                pin['files'].append(dict(source=name, path=path))
                data[path] = b'fixture'
            with mock.object(sync, 'ROOT', root), mock.object(sync, 'LOCK', lock), \
                 mock.object(sync, 'git', return_value=b''), mock.object(sync, 'snapshot', return_value=(pin, data)), \
                 mock.object(sync, 'parse_profiles', return_value=[{'id': 'general'}]), \
                 mock.object(sync.subprocess, 'run') as command, mock.dict(sync.os.environ, {'GITHUB_OUTPUT': ''}), \
                 mock('sys.argv', ['sync_flowseal.py', '--tag', '2.0.1', '--bump-version']):
                sync.main()
                sync.main()
            command.assert_called_once()
            self.assertIn('version = "0.10.1"', (rust / 'Cargo.toml').read_text())
            self.assertIn('version = "0.10.1"', (rust / 'Cargo.lock').read_text())
            self.assertIn('Flowseal 2.0.1', (rust / 'RELEASE.md').read_text(encoding='utf-8'))
            self.assertEqual(json.loads(lock.read_text()), pin)
            self.assertEqual((root / 'legacy/flowseal/general.bat').read_bytes(), b'fixture')
            self.assertFalse((root / 'build').exists())

    def test_retagged_release_cannot_silently_replace_a_pinned_version(self):
        with tempfile.TemporaryDirectory() as directory:
            lock = Path(directory) / 'lock.json'
            lock.write_text(json.dumps(dict(version='1.10.4', commit='a' * 40, files=[])))
            with mock.object(sync, 'LOCK', lock), mock.object(sync, 'git', return_value=b''), \
                 mock.object(sync, 'snapshot', return_value=(dict(version='1.10.4', commit='b' * 40), {})), \
                 mock('sys.argv', ['sync_flowseal.py', '--tag', '1.10.4']):
                with self.assertRaisesRegex(ValueError, 'retagged'): sync.main()

if __name__ == '__main__':
    unittest.main()
