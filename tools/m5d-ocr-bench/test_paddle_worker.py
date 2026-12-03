import unittest

import numpy as np

from paddle_worker import decode, tensor


class LineRecognizerTests(unittest.TestCase):
    def test_ctc_keeps_repeated_zeros_separated_by_a_blank(self):
        self.assertEqual(decode([0, 1, 1, 0, 1, 2, 2, 0], ["0", "O"]), "00O")

    def test_gray_to_tensor_keeps_ratio_and_zero_padding(self):
        pixels = bytes([0] * 16)
        sample = tensor(pixels, 8, 2)
        self.assertEqual(sample.shape, (1, 3, 48, 320))
        self.assertEqual(sample.dtype, np.float32)
        self.assertTrue((sample[:, :, :, :192] == -1).all())
        self.assertTrue((sample[:, :, :, 192:] == 0).all())

    def test_refuses_a_line_that_would_be_cropped_by_the_width_limit(self):
        with self.assertRaises(ValueError):
            tensor(bytes(100), 100, 1)


if __name__ == "__main__":
    unittest.main()
