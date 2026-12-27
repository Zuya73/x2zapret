from pathlib import Path
import tempfile
import unittest
from xml.etree import ElementTree as ET

from architecture import REFERENCES, verify_projects

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = ROOT / 'src/Zapret.Desktop'
NAME = '{http://schemas.microsoft.com/winfx/2006/xaml}Name'


class ArchitectureTests(unittest.TestCase):
    def test_platform_and_project_boundaries(self):
        projects = [ROOT / node.get('Path') for node in ET.parse(ROOT / 'x2zapret.slnx').iter('Project')]
        verify_projects(ROOT, projects)

    def test_reverse_dependencies_and_source_links_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            projects = {}
            for name in REFERENCES:
                path = Path('tests' if name == 'Zapret.Tests' else 'src') / name / (name + '.csproj')
                projects[name] = root / path
                projects[name].parent.mkdir(parents=True)
                projects[name].write_bytes((ROOT / path).read_bytes())
            for extra in ('<ProjectReference Include="../Zapret.Desktop/Zapret.Desktop.csproj"/>',
                          '<Compile Include="../Zapret.Desktop/MainWindow.xaml.cs"/>'):
                project = projects['Zapret.Core']
                text = project.read_text()
                project.write_text(text.replace('</Project>', f'<ItemGroup>{extra}</ItemGroup></Project>'))
                with self.assertRaises(ValueError):
                    verify_projects(root, list(projects.values()))
                project.write_text(text)

    def test_window_does_not_bypass_settings_or_recovery(self):
        for path in [DESKTOP / 'MainWindow.xaml.cs', *(DESKTOP / 'Features').rglob('*.cs')]:
            code = path.read_text(encoding='utf-8')
            self.assertNotRegex(code, r'\b(?:AtomicFile|File)\.\w+\(\s*paths\.(?:Settings|Recovery)\b', str(path))

    def test_navigation_uses_stable_unique_tags_and_panels(self):
        nodes = list(ET.parse(DESKTOP / 'MainWindow.xaml').iter())
        named = {node.get(NAME): node for node in nodes if node.get(NAME)}
        tags = [b.get('Tag') for b in named['NavigationPanel'] if b.get('Click') == 'Navigate_Click']
        self.assertIn('Home', tags)
        self.assertEqual(len(tags), len(set(tags)))
        for tag in tags:
            self.assertIn(tag + 'Panel', named)
        for node in nodes:
            if node.get('Click') == 'Navigate_Click':
                self.assertIn(node.get('Tag'), tags)
