"""Validate compile-time boundaries before running the Windows build."""
from pathlib import Path
import xml.etree.ElementTree as ET

REFERENCES = {
    'Zapret.Core': set(),
    'Zapret.Client': {'Zapret.Core'},
    'Zapret.Desktop': {'Zapret.Core', 'Zapret.Client'},
    'Zapret.Tests': {'Zapret.Core', 'Zapret.Client'},
}


def verify_projects(root: Path, projects):
    paths = {name: root / ('tests' if name == 'Zapret.Tests' else 'src') / name / (name + '.csproj')
             for name in REFERENCES}
    if len(projects) != len(paths) or set(projects) != set(paths.values()):
        raise ValueError('The solution must contain exactly one of each declared project: ' + ', '.join(paths))
    for name, project in paths.items():
        doc = ET.parse(project)
        def resolve(node):
            return (project.parent / node.attrib['Include'].replace('\\', '/')).resolve()

        refs = {resolve(node) for node in doc.iter('ProjectReference')}
        if refs != {paths[dependency] for dependency in REFERENCES[name]}:
            raise ValueError(f'Unexpected dependencies in {name}. Expected {sorted(REFERENCES[name])}.')
        if name != 'Zapret.Desktop':
            if doc.findtext('.//TargetFramework') != 'net10.0' or any(
                    node.text and node.text.lower() == 'true' for key in ('UseWPF', 'UseWindowsForms') for node in doc.iter(key)):
                raise ValueError(f'{name} must remain independent of Windows Desktop.')
        for node in doc.iter('Compile'):
            if 'Include' in node.attrib and not resolve(node).is_relative_to(project.parent):
                raise ValueError(f'{name} must use a project reference instead of linked source: {node.attrib["Include"]}')
