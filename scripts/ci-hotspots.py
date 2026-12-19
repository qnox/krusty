#!/usr/bin/env python3
"""Markdown hotspots of the folded stacks one CI lane sampled.

usage: ci-hotspots.py <lane> <folded stacks> [top]

Prints the functions with the most samples of their own in the lane, and the share of the lane's
samples each has on its own (self) and with it anywhere on the stack (total).
"""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), 'oss-corpus'))
import hotspots  # noqa: E402


def section(lane, stacks, top=15):
    ranked = hotspots.rank(stacks)
    samples = ranked['samples']
    if not samples:
        return [f'### {lane}', '', 'No krusty samples.', '']
    out = [f'### {lane}', '', f'{samples:,} krusty samples.', '',
           '| Function | Self | Total |', '| --- | ---: | ---: |']
    for f in ranked['functions'][:top]:
        cell = f['function'].replace('|', '\\|')
        out.append(f"| `{cell}` | {100 * f['self'] / samples:.1f}% | {100 * f['total'] / samples:.1f}% |")
    return out + ['']


def main():
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    top = int(sys.argv[3]) if len(sys.argv) == 4 else 15
    print('\n'.join(section(sys.argv[1], hotspots.read_folded(sys.argv[2]), top)))


if __name__ == '__main__':
    main()
