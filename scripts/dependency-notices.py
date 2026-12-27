#!/usr/bin/env python3
"""Write the license notices of the crates linked into one released binary.

    scripts/dependency-notices.py <package> <target-triple>     the notices, as Markdown, on stdout
    scripts/dependency-notices.py --permits '<SPDX expression>' exit 0 when a release may link it

The crates are the ones `cargo tree` resolves for the package's normal dependencies on that target,
so a crate only another platform links is not listed. Each crate's license files are read from its
unpacked source; identical texts are printed once, under every crate that carries them. A crate
whose license expression offers no permissive choice fails the run: a release links permissive code
only (AGENTS.md, "Third-party code and licenses").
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
    """The `name version` pairs of the registry crates the package links on the target."""
    tree = cargo("tree", "--locked", "-p", package, "-e", "normal", "--target", target,
                 "--prefix", "none", "--format", "{p}")
    crates = set()
    for line in tree.splitlines():
        fields = line.split()
        # A workspace member prints its path after the version; a registry crate does not.
        if len(fields) >= 2 and not any(field.startswith("(/") for field in fields[2:]):
            crates.add((fields[0], fields[1].lstrip("v")))
    return crates


def license_texts(directory):
    texts = []
    for name in sorted(os.listdir(directory)):
        path = os.path.join(directory, name)
        if LICENSE_FILE.match(name) and os.path.isfile(path):
            with open(path, encoding="utf-8", errors="replace") as file:
                texts.append((name, file.read().strip()))
    return texts


def notices(package, target):
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1"))
    by_identity = {(p["name"], p["version"]): p for p in metadata["packages"]}
    crates, refused, by_text = [], [], {}
    for identity in sorted(linked_crates(package, target)):
        crate = by_identity[identity]
        expression = crate.get("license") or ""
        label = f"{crate['name']} {crate['version']}"
        if not permits(expression):
            refused.append(f"{label}: {expression or 'no license expression'}")
            continue
        crates.append((label, expression, crate.get("repository") or ""))
        for _, text in license_texts(os.path.dirname(crate["manifest_path"])):
            by_text.setdefault(text, []).append(label)
    if refused:
        sys.exit("a release may link permissive crates only; refused:\n  " + "\n  ".join(refused))

    out = [
        f"# Notices for the crates linked into {package} ({target})",
        "",
        "This binary links the crates below. Each is used under the license its row names; where a",
        "crate offers a choice, any of the offered licenses may be taken. The license files the",
        "crates carry follow the table, each printed once under the crates that carry it.",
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
