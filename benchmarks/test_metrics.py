import unittest
from pathlib import Path

from metrics import distribution, latency, summarize

RED = (225, 65, 50)
BLUE = (45, 165, 230)
DARK_RED = (135, 39, 30)
DARK_BLUE = (27, 99, 138)
BLACK = (0, 0, 0)


class LatencyTests(unittest.TestCase):
    def test_startup_ignores_loading_screen(self):
        samples = [
            (10, BLACK, BLACK),
            (20, (215, 215, 225), BLACK),
            (30, RED, BLACK),
            (40, RED, DARK_RED),
        ]
        self.assertEqual(latency(samples, None), {"visible_ms": 30, "complete_ms": 40})

    def test_completion_requires_both_pixels_to_stay_near_the_target(self):
        samples = [
            (1, RED, DARK_RED),
            (12, (200, 80, 60), DARK_RED),
            (30, BLUE, DARK_RED),
            (40, BLUE, DARK_BLUE),
            (50, BLUE, (20, 74, 85)),
            (60, BLUE, (26, 98, 137)),
            (70, BLUE, DARK_BLUE),
        ]
        self.assertEqual(
            latency(samples, (RED, DARK_RED)), {"visible_ms": 12, "complete_ms": 60}
        )

    def test_unchanged_backdrop_is_invalid(self):
        with self.assertRaises(RuntimeError):
            latency([(10, BLUE, DARK_RED)], (RED, DARK_RED))


class SummaryTests(unittest.TestCase):
    def test_percentiles_are_nearest_rank(self):
        self.assertEqual(
            distribution(range(100, 0, -1)),
            {"n": 100, "median": 50.5, "p95": 95, "p99": 99},
        )

    def test_passes_and_processes_stay_separate(self):
        slow = {"visible_ms": 80, "complete_ms": 200}
        fast = {"visible_ms": 20, "complete_ms": 50}
        motion = {"changes_ms": [10, 25, 45], "seconds": 1}
        run = {
            "idle_cpu_pct": 0,
            "idle_rss_mib": 100,
            "peak_rss_mib": 200,
            "peak_vram_mib": None,
            "startup": slow,
            "first": [slow],
            "repeat": [fast],
            "zoom": motion,
            "pan": motion,
        }
        summary = summarize([run, run], Path(__file__))
        self.assertIsNone(summary["peak_vram_mib"])
        self.assertEqual(summary["nav_first_complete_ms"]["median"], 200)
        self.assertEqual(summary["nav_repeat_complete_ms"]["median"], 50)
        self.assertEqual(summary["zoom_interval_ms"]["n"], 4)
        self.assertEqual(summary["pan_interval_ms"]["median"], 17.5)
