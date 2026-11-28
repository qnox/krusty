// The compatibility page lists the quirk table's entries per supported release; this checks the
// reader against the real table and the built page against the reader, so an entry the reader
// skips or a release the page leaves out fails the site build. Run after `npm run build`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { affects, collectQuirks, parseQuirks, readQuirks } from "../scripts/quirks.mjs";

const source = readFileSync(new URL("../../crates/krusty-core/src/kotlin_version/quirks.rs", import.meta.url), "utf8");
const html = readFileSync(new URL("../dist/compatibility/index.html", import.meta.url), "utf8");

test("the reader takes every entry of the quirk table", () => {
  const entries = source.slice(source.search(/^quirks!\s*\{/m)).match(/^\s{4}[A-Z]\w*\s*\{/gm) ?? [];
  const names = parseQuirks(source).map((q) => q.name);
  assert.deepEqual(names, entries.map((e) => e.trim().replace(/\s*\{$/, "")));
});

test("the page lists each supported release's quirks, and only those", () => {
  const { quirks, supported } = readQuirks();
  for (const version of supported) {
    assert.ok(html.includes(`id="kotlin-${version}"`), `no section for Kotlin ${version}`);
    for (const q of quirks) {
      assert.equal(html.includes(`id="kotlin-${version}-${q.name}"`), affects(q, version), `${q.name} under Kotlin ${version}`);
    }
  }
});

test("a release range follows the table's rule: since ≤ release < fixed_in", () => {
  const table = `quirks! {
    /// Present from 2.4.20 up to 2.5.0.
    Ranged { since: Some(KotlinVersion::new(2, 4, 20)), fixed_in: Some(KotlinVersion::V2_5_0), defect: true }
    /// Always present.
    Open {
        since: None,
        fixed_in: None,
        kind: QuirkKind::PlatformDivergence,
    }
}`;
  const data = collectQuirks(table, "2.4.10 -\n2.4.21 abc\n2.5.0 def\n");
  assert.deepEqual(data.byRelease.map((r) => [r.version, r.quirks.map((q) => q.name)]), [
    ["2.5.0", ["Open"]],
    ["2.4.21", ["Ranged", "Open"]],
    ["2.4.10", ["Open"]],
  ]);
  assert.deepEqual(data.quirks.map((q) => q.kind), ["defect", "divergence"]);
});

test("an entry the reader cannot read fails the build", () => {
  assert.throws(() => parseQuirks("quirks! {\n    /// Doc.\n    Odd { since: Some(2.5), fixed_in: None, defect: true }\n}"), /cannot read the release/);
  assert.throws(() => parseQuirks("quirks! {\n    Undocumented { since: None, fixed_in: None, defect: true }\n}"), /no doc comment/);
  assert.throws(() => parseQuirks("quirks! {\n    /// Doc.\n    NoKind { since: None, fixed_in: None }\n}"), /neither/);
});
