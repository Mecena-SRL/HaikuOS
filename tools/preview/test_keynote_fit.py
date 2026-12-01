"""Test dell'autofit del corpo Keynote e dell'indicatore "+N righe". Uso: python3 -m unittest test_keynote_fit"""
import unittest
from PIL import Image, ImageDraw
from keynote_screen import fit_body, body_rows, BODY_PT, MIN_BODY_PT

BOX_TOP, BOX_BOTTOM, WIDTH = 60, 440, 560

def draw():
    return ImageDraw.Draw(Image.new('RGB', (800, 480)))

class KeynoteFit(unittest.TestCase):
    def test_short_body_keeps_base_size(self):
        f, rows, over = fit_body(draw(), ['una riga', 'due'], BOX_TOP, BOX_BOTTOM, WIDTH, 1.0)
        self.assertEqual(f.size, BODY_PT)
        self.assertEqual(over, 0)
        self.assertEqual(len(rows), 2)

    def test_body_shrinks_until_it_fits(self):
        body = ['frase lunga da andare a capo nel riquadro numero %d con parole in più' % i for i in range(12)]
        d = draw()
        f, rows, over = fit_body(d, body, BOX_TOP, BOX_BOTTOM, WIDTH, 1.0)
        self.assertEqual(over, 0)
        self.assertLess(f.size, BODY_PT)
        self.assertGreaterEqual(f.size, MIN_BODY_PT)
        self.assertLessEqual(rows[-1][0] + f.size, BOX_BOTTOM)

    def test_overflow_at_minimum_is_counted(self):
        body = ['riga %d con abbastanza parole da andare a capo nel riquadro' % i for i in range(60)]
        f, rows, over = fit_body(draw(), body, BOX_TOP, BOX_BOTTOM, WIDTH, 1.0)
        self.assertEqual(f.size, MIN_BODY_PT)
        self.assertGreater(over, 0)
        total = len(body_rows(draw(), body, f, WIDTH, 0))
        self.assertEqual(len(rows) + over, total)
        self.assertLessEqual(rows[-1][0] + f.size, BOX_BOTTOM)  # nulla disegnato sotto il bordo

if __name__ == '__main__':
    unittest.main()
