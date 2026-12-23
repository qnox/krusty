#!/usr/bin/env python3
"""Where krusty spends its CPU time in a corpus build, from the build's sampled call stacks.

usage: hotspots.py fold [--dso REGEX] < perf script output > <folded stacks>

`fold` reads `perf script` output and writes one line per distinct call stack, root first, frames
joined by `;`, then its sample count: the format flame graph tools read. With `--dso`, only the
samples with a frame in a matching object (a krusty binary, as opposed to a JVM or a build tool
sampled system-wide beside it) are kept.
`compare.py` ranks the functions of those stacks with `rank`.
"""
import collections
import re
import sys

# A legacy-mangled Rust symbol ends in its hash; it would split one function across builds.
RUST_HASH = re.compile(r'::h[0-9a-f]{16}$')
# `perf script` callchain line: address, symbol with offset, then the object in parentheses.
FRAME = re.compile(r'^\s*[0-9a-f]+\s+(.*?)(?:\+0x[0-9a-f]+)?\s+\((.*)\)$')


def frame_name(symbol, dso):
    if symbol and symbol != '[unknown]':
        return RUST_HASH.sub('', symbol)
    return f"[{dso.rsplit('/', 1)[-1]}]" if dso else '[unknown]'


def fold(lines, dso=None):
    """{stack: samples} from `perf script` output: a header line per sample, then its frames leaf
    first, then a blank line. With `dso`, a regex, only samples with a frame in a matching object."""
    wanted = re.compile(dso) if dso else None
    stacks = collections.Counter()
    frames = []
    matched = wanted is None
    for line in list(lines) + ['']:
        if not line.strip():
            if frames and matched:
                stacks[';'.join(reversed(frames))] += 1
            frames = []
            matched = wanted is None
            continue
        if line[0].isspace():
            m = FRAME.match(line.rstrip('\n'))
            if m:
                frames.append(frame_name(*m.groups()))
                if wanted and wanted.search(m.group(2)):
                    matched = True
    return stacks


def read_folded(path):
    stacks = collections.Counter()
    try:
        with open(path) as f:
            for line in f:
                stack, _, count = line.rstrip('\n').rpartition(' ')
                if stack and count.isdigit():
                    stacks[stack] += int(count)
    except OSError:
        pass
    return stacks


def rank(stacks, min_share=0.001):
    """The total sample count, and every function with at least `min_share` of the samples either
    of its own (`self`, as the leaf frame) or with it anywhere on the stack (`total`), most self time
    first. A caller with no time of its own is kept for its total, and the cut stays small, so the
    corpus report can add the projects up before it picks its top functions."""
    own, inclusive = collections.Counter(), collections.Counter()
    for stack, count in stacks.items():
        frames = stack.split(';')
        own[frames[-1]] += count
        for name in set(frames):
            inclusive[name] += count
    samples = sum(stacks.values())
    kept = [name for name in inclusive if max(own[name], inclusive[name]) >= min_share * samples]
    kept.sort(key=lambda name: (-own[name], -inclusive[name], name))
    return dict(samples=samples,
                functions=[dict(function=name, self=own[name], total=inclusive[name]) for name in kept])


def main():
    args = sys.argv[1:]
    if args[:1] != ['fold'] or len(args) not in (1, 3) or (len(args) == 3 and args[1] != '--dso'):
        sys.exit(__doc__)
    dso = args[2] if len(args) == 3 else None
    for stack, count in sorted(fold(sys.stdin, dso).items()):
        print(f'{stack} {count}')


if __name__ == '__main__':
    main()
