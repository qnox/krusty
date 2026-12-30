import { test } from "node:test";
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { readPluginSuites, readSupportedReleases, suiteUrl, supportedReleases, upstreamSuites } from "../scripts/plugins.mjs";
import { PLUGINS } from "../scripts/metrics.mjs";

const repo = resolve(import.meta.dirname, "../..");

test("a descriptor's upstream directories are its suite", () => {
  assert.deepEqual(upstreamSuites("plugin = p\n# upstream = not/this\nupstream = a/box\nupstream = b/box\n"), ["a/box", "b/box"]);
  assert.deepEqual(upstreamSuites("plugin = p\n"), []);
});

test("releases come from the manifest, newest first, without comments and modeled releases", () => {
  assert.deepEqual(supportedReleases("# c\n#modeled 2.6.0\n\n2.4.21  abc\n2.5.0 def\n"), ["2.5.0", "2.4.21"]);
});

test("the repository's descriptors and manifest read", () => {
  const suites = readPluginSuites(PLUGINS.map(([id]) => id), repo);
  assert.deepEqual(suites.get("parcelize"), ["plugins/parcelize/parcelize-compiler/testData/box"]);
  assert.deepEqual(suites.get("assignment"), ["plugins/assign-plugin/testData/codegen"]);
  assert.deepEqual(suites.get("sam-with-receiver"), ["plugins/sam-with-receiver/testData/codegen"]);
  assert.deepEqual(suites.get("powerassert"), []);
  assert.ok(readSupportedReleases(repo).length > 0);
  assert.equal(suiteUrl("a/box", "2.5.0"), "https://github.com/JetBrains/kotlin/tree/v2.5.0/a/box");
});
