#!/usr/bin/env python3
"""hotspots.py: `perf script` stacks fold root first without Rust hashes, and rank by self time."""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import hotspots  # noqa: E402

PERF_SCRIPT = '''\
krusty
\t    55d0a1 memchr::memmem::Finder::find::h0123456789abcdef+0x21 (/w/krusty)
\t    55d0b2 zip::read::ZipArchive::new+0x10 (/w/krusty)
\t    55d0c3 krusty::main+0x5 (/w/krusty)

krusty
\t    55d0a1 memchr::memmem::Finder::find::h0123456789abcdef+0x30 (/w/krusty)
\t    55d0b2 zip::read::ZipArchive::new+0x10 (/w/krusty)
\t    55d0c3 krusty::main+0x5 (/w/krusty)

krusty
\t    7f0001 [unknown] (/usr/lib/x86_64-linux-gnu/libc.so.6)
\t    55d0c3 krusty::main+0x9 (/w/krusty)
'''


class Hotspots(unittest.TestCase):
    def test_stacks_fold_root_first(self):
        self.assertEqual(hotspots.fold(PERF_SCRIPT.splitlines(keepends=True)), {
            'krusty::main;zip::read::ZipArchive::new;memchr::memmem::Finder::find': 2,
            'krusty::main;[libc.so.6]': 1,
        })

    def test_dso_keeps_only_samples_with_a_frame_in_it(self):
        perf = PERF_SCRIPT + """
java
\t    7f0002 JVM_Sleep+0x1 (/usr/lib/jvm/libjvm.so)
\t    7f0003 start_thread+0x3 (/usr/lib/libc.so.6)
"""
        lines = perf.splitlines(keepends=True)
        self.assertEqual(sum(hotspots.fold(lines).values()), 4)
        self.assertEqual(sum(hotspots.fold(lines, r'/w/krusty$').values()), 3)

    def test_functions_rank_by_their_own_samples(self):
        stacks = hotspots.fold(PERF_SCRIPT.splitlines(keepends=True))
        self.assertEqual(hotspots.rank(stacks), dict(samples=3, functions=[
            dict(function='memchr::memmem::Finder::find', self=2, total=2),
            dict(function='[libc.so.6]', self=1, total=1),
            dict(function='krusty::main', self=0, total=3),
            dict(function='zip::read::ZipArchive::new', self=0, total=2),
        ]))
        # Below the cut, a function is dropped whatever its role.
        self.assertEqual([f['function'] for f in hotspots.rank(stacks, min_share=0.5)['functions']],
                         ['memchr::memmem::Finder::find', 'krusty::main', 'zip::read::ZipArchive::new'])


if __name__ == '__main__':
    unittest.main()
