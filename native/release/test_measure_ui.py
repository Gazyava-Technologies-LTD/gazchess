import runpy
import unittest
from pathlib import Path


summarize = runpy.run_path(str(Path(__file__).resolve().parents[1] / "measure-ui.py"))["summarize"]


class AnimationSummaryTests(unittest.TestCase):
    def test_quick_full_and_mixed_runs(self):
        slow = {"fps": 40, "p95_ms": 24, "max_ms": 33}
        fast = {"fps": 60, "p95_ms": 16, "max_ms": 25}
        one = ({"n": 1, "median": 40, "worst": 40},
               {"n": 1, "median": 24, "worst": 24}, 33)
        both = ({"n": 2, "median": 50, "worst": 40},
                {"n": 2, "median": 20, "worst": 24}, 33)
        for animations, expected in [
            ([None, None], (None, None, None)),
            ([None, slow, None], one),
            ([slow, fast], both),
        ]:
            with self.subTest(animations=animations):
                result = summarize([
                    {"widget_ms_from_spawn": 100, "settings_ms": [10],
                     "theme_ms": [], "animation": animation, "idle": None}
                    for animation in animations
                ])
                self.assertEqual(
                    tuple(result[key] for key in ("animation_fps", "frame_p95_ms", "max_frame_ms")),
                    expected,
                )


if __name__ == "__main__":
    unittest.main()
