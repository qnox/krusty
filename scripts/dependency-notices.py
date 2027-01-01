#!/usr/bin/env python3
"""Write the license notices of the crates linked into one released binary.

    scripts/dependency-notices.py <package> <target-triple>     the notices, as Markdown, on stdout
    scripts/dependency-notices.py --permits '<SPDX expression>' exit 0 when a release may link it

The crates are the ones `cargo tree` resolves for the package's normal dependencies on that target,
so a crate only another platform links is not listed. Each crate's license files are read from its
unpacked source, or from `scripts/dependency-licenses/<crate>/` when the crate publishes none;
identical texts are printed once, under every crate that carries them. Two things fail the run: a
crate whose license expression offers no permissive choice, since a release links permissive code
only (AGENTS.md, "Third-party code and licenses"), and a crate with no license text, since the text
has to accompany the binary.
"""
import json
import os
import re
import subprocess
import sys

PERMISSIVE = {
    "MIT", "MIT-0", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD",
    "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "CC0-1.0", "BSL-1.0",
}
SUPPLIED_TEXTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "dependency-licenses")
LICENSE_FILE = re.compile(r"^(LICEN[SC]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)", re.I)


def permits(expression):
    """Whether an SPDX expression can be satisfied by permissive licenses alone.

    `OR` offers a choice and `AND` requires every operand, with `AND` binding tighter and
    parentheses grouping. Cargo's legacy `A/B` spelling means `A OR B`. A `WITH` exception only
    adds permissions, so the license it qualifies decides. An expression that does not parse is
    not permitted.
    """
    tokens = re.findall(r"\(|\)|[^\s()]+", expression.replace("/", " OR "))
    position = 0

    def peek():
        return tokens[position] if position < len(tokens) else None

    def take():
        nonlocal position
        position += 1
        return tokens[position - 1]

    def license_term():
        if peek() == "(":
            take()
            permitted = alternatives()
            if peek() != ")":
                raise ValueError(expression)
            take()
            return permitted
        if peek() in (None, ")", "AND", "OR", "WITH"):
            raise ValueError(expression)
        permitted = take() in PERMISSIVE
        if peek() == "WITH":
            take()
            if peek() in (None, "(", ")", "AND", "OR", "WITH"):
                raise ValueError(expression)
            take()
        return permitted

    def conjunction():
        permitted = license_term()
        while peek() == "AND":
            take()
            permitted = license_term() and permitted
        return permitted

    def alternatives():
        permitted = conjunction()
        while peek() == "OR":
            take()
            permitted = conjunction() or permitted
        return permitted

    try:
        permitted = alternatives()
    except ValueError:
        return False
    return permitted and position == len(tokens)


def cargo(*arguments):
    return subprocess.check_output(("cargo",) + arguments, text=True)


def linked_crates(package, target):
    """The `name version` pairs of the crates the package links on the target."""
    return tree_crates(cargo("tree", "--locked", "-p", package, "-e", "normal", "--target", target,
                             "--prefix", "none", "--format", "{p}"))


def tree_crates(tree):
    """The `name version` pair that starts each line of `cargo tree --format {p}` output."""
    crates = set()
    for line in tree.splitlines():
        fields = line.split()
        if len(fields) >= 2:
            crates.add((fields[0], fields[1].lstrip("v")))
    return crates


def is_third_party(crate):
    """Whether a `cargo metadata` package comes from outside this workspace.

    Cargo records where it fetched a package in `source`; a workspace member or another path
    dependency has none. The path `cargo tree` prints is no test: its spelling is the host's.
    """
    return crate.get("source") is not None


def license_texts(directory, supplied):
    """The `(file, text)` license files of one crate.

    A crate's own files are read from anywhere in its unpacked source, so the license of sources
    it bundles in a subfolder is included. `supplied` is the folder of texts checked in for a crate
    that publishes none; it is read only for such a crate, and one left behind for a crate that
    has since begun to carry its text is an error, as is a crate with no text from either place.
    """
    texts = []
    for folder, _, names in sorted(os.walk(directory)):
        for name in sorted(names):
            if LICENSE_FILE.match(name):
                path = os.path.join(folder, name)
                with open(path, encoding="utf-8", errors="replace") as file:
                    texts.append((os.path.relpath(path, directory), file.read().strip()))
    if not os.path.isdir(supplied):
        if not texts:
            raise LookupError(f"no license text in the crate and none in {supplied}")
        return texts
    if texts:
        raise LookupError(f"the crate carries its license text; delete {supplied}")
    for name in sorted(os.listdir(supplied)):
        with open(os.path.join(supplied, name), encoding="utf-8") as file:
            texts.append((name, file.read().strip()))
    if not texts:
        raise LookupError(f"{supplied} is empty")
    return texts


def notices(package, target):
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1"))
    by_identity = {(p["name"], p["version"]): p for p in metadata["packages"]}
    crates, refused, without_text, by_text = [], [], [], {}
    for identity in sorted(linked_crates(package, target)):
        crate = by_identity[identity]
        if not is_third_party(crate):
            continue
        expression = crate.get("license") or ""
        label = f"{crate['name']} {crate['version']}"
        if not permits(expression):
            refused.append(f"{label}: {expression or 'no license expression'}")
            continue
        crates.append((label, expression, crate.get("repository") or ""))
        try:
            texts = license_texts(os.path.dirname(crate["manifest_path"]),
                                  os.path.join(SUPPLIED_TEXTS, crate["name"]))
        except LookupError as problem:
            without_text.append(f"{label}: {problem}")
            continue
        for _, text in texts:
            by_text.setdefault(text, []).append(label)
    if refused:
        sys.exit("a release may link permissive crates only; refused:\n  " + "\n  ".join(refused))
    if without_text:
        sys.exit("every linked crate ships with its license text:\n  " + "\n  ".join(without_text))

    out = [
        f"# Notices for the crates linked into {package} ({target})",
        "",
        "This binary links the crates below. Each is used under the license its row names; where a",
        "crate offers a choice, any of the offered licenses may be taken. The license texts of",
        "the crates follow the table, each printed once under the crates it covers.",
        "",
        "| Crate | License | Source |",
        "|---|---|---|",
    ]
    out += [f"| {label} | {expression} | {repository} |" for label, expression, repository in crates]
    for text, labels in sorted(by_text.items(), key=lambda item: (item[1], item[0])):
        out += ["", "## " + ", ".join(labels), "", "```", text.replace("```", "'''"), "```"]
    return "\n".join(out) + "\n"


def main(arguments):
    if len(arguments) == 2 and arguments[0] == "--permits":
        return 0 if permits(arguments[1]) else 1
    if len(arguments) != 2:
        sys.exit(__doc__)
    sys.stdout.write(notices(*arguments))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
