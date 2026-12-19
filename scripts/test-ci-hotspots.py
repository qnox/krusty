#!/usr/bin/env python3
"""ci-hotspots.py: a lane's folded stacks become a ranked markdown table."""
import collections
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import importlib.util  # noqa: E402

spec = importlib.util.spec_from_file_location('ci_hotspots', os.path.join(os.path.dirname(os.path.abspath(__file__)), 'ci-hotspots.py'))
ci_hotspots = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_hotspots)


class CiHotspots(unittest.TestCase):
    def test_table_ranks_functions_by_self_samples(self):
        stacks = collections.Counter({'main;parse': 3, 'main;resolve;unify': 1})
        self.assertEqual(ci_hotspots.section('e2e', stacks, top=2), [
            '### e2e', '', '4 krusty samples.', '',
            '| Function | Self | Total |', '| --- | ---: | ---: |',
            '| `parse` | 75.0% | 75.0% |', '| `unify` | 25.0% | 25.0% |', ''])

    def test_a_lane_without_samples_says_so(self):
        self.assertEqual(ci_hotspots.section('e2e', collections.Counter()),
                         ['### e2e', '', 'No krusty samples.', ''])


if __name__ == '__main__':
    unittest.main()
