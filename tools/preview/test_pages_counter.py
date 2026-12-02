"""Test del contatore pagina di pages_scroll.py. Uso: python3 -m unittest test_pages_counter"""
import os, tempfile, unittest, zipfile
from pages_scroll import layout, current_page

def make_docx(path, n):
    body = ''.join('<w:p><w:r><w:t>Paragrafo %d: testo di prova per il conteggio delle pagine.</w:t></w:r></w:p>' % i
                   for i in range(n))
    with zipfile.ZipFile(path, 'w') as z:
        z.writestr('word/document.xml', '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>%s</w:body></w:document>' % body)

class PagesCounter(unittest.TestCase):
    def test_scroll_updates_current_page(self):
        self.assertEqual(current_page(0, 8), 1)
        self.assertEqual(current_page(1500, 8), 2)
        self.assertEqual(current_page(4000, 8), 3)
        self.assertEqual(current_page(10**6, 8), 8)  # mai oltre l'ultima pagina

    def test_total_comes_from_layout(self):
        d = tempfile.mkdtemp()
        short, long_ = os.path.join(d, 's.docx'), os.path.join(d, 'l.docx')
        make_docx(short, 3)
        make_docx(long_, 140)
        self.assertEqual(len(layout(short)[0]), 1)
        self.assertGreater(len(layout(long_)[0]), 1)

if __name__ == '__main__':
    unittest.main()
