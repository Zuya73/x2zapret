"""Cross-platform checks for the WPF palettes and the NSIS artwork."""
from pathlib import Path
import re
import struct
import unittest
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = ROOT / 'src/Zapret.Desktop'
KEY = '{http://schemas.microsoft.com/winfx/2006/xaml}Key'
NAME = '{http://schemas.microsoft.com/winfx/2006/xaml}Name'


def palette(name):
    theme = ElementTree.parse(DESKTOP / 'Themes' / f'{name}.xaml')
    return {item.attrib[KEY]: item.get('Color') for item in theme.getroot()}


def luminance(color):
    def linear(channel):
        c = channel / 255
        return c / 12.92 if c <= .04045 else ((c + .055) / 1.055) ** 2.4

    r, g, b = map(linear, bytes.fromhex(color.removeprefix('#')))
    return .2126 * r + .7152 * g + .0722 * b


class DesktopDesignTests(unittest.TestCase):
    def test_theme_keys(self):
        keys = palette('Dark').keys()
        self.assertEqual(keys, palette('Light').keys())
        for path in DESKTOP.glob('*.xaml'):
            references = set(re.findall(r'{DynamicResource (\w+)}', path.read_text(encoding='utf-8')))
            self.assertFalse(references - keys, f'{path.name}: {references - keys}')

    def test_x2air_artwork(self):
        window = ElementTree.parse(DESKTOP / 'MainWindow.xaml')
        sources = [image.get('Source') for image in window.iterfind('.//{*}Image')]
        self.assertGreaterEqual(sources.count('{DynamicResource BrandMark}'), 2)
        self.assertIn('{DynamicResource BrandEmblem}', sources)
        for theme, asset in [('Dark', 'x2air.png'), ('Light', 'x2air-ink.png')]:
            elements = ElementTree.parse(DESKTOP / 'Themes' / f'{theme}.xaml').getroot()
            resources = {node.attrib[KEY]: node for node in elements}
            self.assertTrue(resources['BrandArtwork'].get('UriSource').endswith('/Assets/' + asset))
            self.assertTrue((DESKTOP / 'Assets' / asset).is_file())
            for key in ('BrandMark', 'BrandEmblem'):
                self.assertEqual(resources[key].get('Source'), '{StaticResource BrandArtwork}')

    def test_monochrome_themes(self):
        for theme in ('Dark', 'Light'):
            elements = ElementTree.parse(DESKTOP / 'Themes' / f'{theme}.xaml')
            for node in elements.iter():
                color = node.get('Color')
                if color:
                    with self.subTest(theme=theme, color=color):
                        self.assertEqual(len(set(bytes.fromhex(color[-6:]))), 1)

    def test_text_contrast(self):
        for theme in ('Dark', 'Light'):
            colors = palette(theme)

            def check(text, background):
                with self.subTest(theme=theme, text=text, background=background):
                    low, high = sorted(luminance(colors[key + 'Brush']) for key in (text, background))
                    self.assertGreaterEqual((high + .05) / (low + .05), 4.5)

            check('AccentForeground', 'Accent')
            for surface in ('Background', 'Sidebar', 'Raised', 'Field', 'Panel', 'Selected'):
                for label in ('Text', 'Muted', 'Subtle', 'Accent'):
                    check(label, surface)

    def test_keyboard_focus(self):
        app = ElementTree.parse(DESKTOP / 'App.xaml')
        styles = {style.get(KEY) or style.get('TargetType'): style for style in app.iterfind('.//{*}Style')}
        for control in ('ComboBox', 'TextBox', 'DataGridCell'):
            with self.subTest(control=control):
                setter = styles[control].find("./{*}Setter[@Property='FocusVisualStyle']")
                resource = re.fullmatch(r'{StaticResource (\w+)}', setter.get('Value')).group(1)
                outline = styles[resource].find('.//{*}Border')
                self.assertEqual(outline.get('BorderBrush'), '{DynamicResource FocusBrush}')
                self.assertEqual(outline.get('IsHitTestVisible'), 'False')
        for control in ('CheckBox', 'Switch'):
            with self.subTest(control=control):
                style = styles[control]
                outlines = [node for node in style.iterfind('.//{*}Border') if node.get(NAME) == 'FocusRing']
                self.assertEqual(len(outlines), 1)
                self.assertEqual(outlines[0].get('IsHitTestVisible'), 'False')
                trigger = style.find(".//{*}Trigger[@Property='IsKeyboardFocused'][@Value='True']")
                self.assertEqual(trigger.find("./{*}Setter[@TargetName='FocusRing']").get('Value'),
                                 '{DynamicResource FocusBrush}')
        for theme in ('Dark', 'Light'):
            colors = palette(theme)
            for surface in ('Field', 'Panel', 'Raised', 'Hover', 'Selected'):
                with self.subTest(theme=theme, surface=surface):
                    low, high = sorted(luminance(colors[key + 'Brush']) for key in ('Focus', surface))
                    self.assertGreaterEqual((high + .05) / (low + .05), 3)

    def test_motion_respects_system_preference(self):
        app = ElementTree.parse(DESKTOP / 'App.xaml')
        progress = app.find(".//{*}Style[@TargetType='ProgressBar']")
        self.assertEqual(progress.find("./{*}Setter[@Property='ui:Motion.AllowSweep']").get('Value'),
                         '{DynamicResource {x:Static SystemParameters.ClientAreaAnimationKey}}')
        for trigger in app.iterfind('.//{*}MultiTrigger'):
            if trigger.find('.//{*}BeginStoryboard') is None:
                continue
            conditions = {c.get('Property') for c in trigger.iterfind(".//{*}Condition[@Value='True']")}
            self.assertTrue({'IsVisible', 'ui:Motion.AllowSweep'} <= conditions)
            self.assertIsNotNone(trigger.find('.//{*}RemoveStoryboard'))
        for popup in app.iterfind('.//{*}Popup'):
            self.assertEqual(popup.get('PopupAnimation'), 'None')

    def test_installer_bitmaps(self):
        for name, width, height in [('header', 150, 57), ('rail', 164, 314)]:
            with self.subTest(name=name):
                asset = ROOT / 'build/branding' / name
                svg = ElementTree.parse(asset.with_suffix('.svg')).getroot()
                data = asset.with_suffix('.bmp').read_bytes()
                self.assertEqual(data[:2], b'BM')
                w, h, planes, depth, compression = struct.unpack_from('<iiHHI', data, 18)
                self.assertEqual((w, h), (int(svg.attrib['width']), int(svg.attrib['height'])))
                self.assertEqual((w, h), (width * 2, height * 2))
                self.assertEqual((planes, depth, compression), (1, 24, 0))
