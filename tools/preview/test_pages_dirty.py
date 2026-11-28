"""Stato di modifica di pages_scroll.py. Uso: python3 -m unittest test_pages_dirty"""
import os, tempfile, unittest
from PIL import Image
from pages_scroll import screen

FIX = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'office', 'tests', 'fixtures', 'sample.docx')

class PagesDirty(unittest.TestCase):
    def render(self, dirty):
        out = os.path.join(tempfile.mkdtemp(), 'p.png')
        screen(FIX, out, dirty=dirty)
        return Image.open(out).convert('RGB')

    def test_dirty_dot_and_save_enabled(self):
        clean, dirty = self.render(False), self.render(True)
        self.assertEqual(clean.size, (800, 480))
        # punto nella barra del titolo, a destra del nome centrato
        diff = [(x, y) for x in range(400, 560) for y in range(8, 20)
                if clean.getpixel((x, y)) != dirty.getpixel((x, y))]
        self.assertTrue(diff, 'il punto di modifica non compare')
        # Salva: testo grigio quando pulito, scuro quando sporco (la barra degli strumenti cambia)
        tools = [(x, y) for x in range(0, 400) for y in range(36, 62)
                 if clean.getpixel((x, y)) != dirty.getpixel((x, y))]
        self.assertTrue(tools, 'Salva non cambia stato')

if __name__ == '__main__':
    unittest.main()
