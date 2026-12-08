from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from native_marketplace import plugin_short_description


class ListingSubtitleTests(unittest.TestCase):
    def test_preserves_short_copy_and_limits_long_copy_at_word_boundaries(self) -> None:
        for source, expected in (
            ("Publish a reusable cloud skill", "Publish a reusable cloud skill"),
            ("a" * 30 + " more", "a" * 30),
            ("a" * 31, "a" * 30),
            ("Prepare a concise incident evidence briefing", "Prepare a concise incident"),
        ):
            with self.subTest(source=source):
                result = plugin_short_description(source)
                self.assertEqual(result, expected)
                self.assertLessEqual(len(result), 30)
