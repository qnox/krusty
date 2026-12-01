// The compatibility page lists the quirk table's entries per supported release; this checks the
// reader against the real table and the built page against the reader, so an entry the reader
// skips or a release the page leaves out fails the site build. Run after `npm run build`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { affects, collectQuirks, parseQuirks, parseVersions, readQuirks } from "../scripts/quirks.mjs";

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
        kind: QuirkKind::PlatformBehavior,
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

test("releases order as KotlinVersion orders them: Beta, then RC, then stable", () => {
  const manifest = "2.5.0 a\n2.5.0-RC2 b\n2.4.21 c\n2.5.0-RC d\n2.5.0-Beta1 e\n2.10.0 f\n";
  assert.deepEqual(parseVersions(manifest), ["2.4.21", "2.5.0-Beta1", "2.5.0-RC", "2.5.0-RC2", "2.5.0", "2.10.0"]);
  assert.throws(() => parseVersions("2.5.0-M1 a\n"), /cannot read the Kotlin release/);
});

test("a pre-release has a quirk as the table's numeric bounds say", () => {
  // The table's `precedes` compares major.minor.patch only: a quirk fixed in 2.5.0 is fixed in
  // the 2.5.0 pre-releases too, and one since 2.5.0 is already in them.
  const fixed = { since: null, fixedIn: "2.5.0" };
  const introduced = { since: "2.5.0", fixedIn: null };
  for (const rc of ["2.5.0-Beta1", "2.5.0-RC", "2.5.0-RC2"]) {
    assert.equal(affects(fixed, rc), false, `fixed_in 2.5.0 on ${rc}`);
    assert.equal(affects(introduced, rc), true, `since 2.5.0 on ${rc}`);
  }
  assert.equal(affects(fixed, "2.4.21"), true);
  assert.equal(affects(introduced, "2.4.21"), false);
});

test("the platforms list is read, and a bracketed field does not split the entry", () => {
  const table = `quirks! {
    /// Wasm only.
    WasmOnly {
        since: None,
        fixed_in: None,
        kind: PlatformBehavior,
        platforms: [WasmJs, WasmWasi],
    }
    /// An output detail.
    Detail { since: None, fixed_in: None, kind: Output, platforms: [] }
}`;
  const [wasm, detail] = parseQuirks(table);
  assert.deepEqual(wasm.platforms, ["Wasm (JS)", "Wasm (WASI)"]);
  assert.deepEqual(wasm.extra, {});
  assert.deepEqual(detail.platforms, []);
  assert.throws(() => parseQuirks("quirks! {\n    /// Doc.\n    Odd { since: None, fixed_in: None, kind: Defect, platforms: [Jsvm] }\n}"), /unknown platform/);
});
