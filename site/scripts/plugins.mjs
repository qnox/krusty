// What the plugin table takes straight from the repository: each plugin's box test suite, from its
// corpus descriptor (src/plugins/<name>/boxes/corpus.txt), and the supported Kotlin releases.
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { compareKotlinVersions } from "./metrics.mjs";

// The site is built from site/, and Astro bundles this module before running it.
const root = resolve(process.cwd(), "..");

/** The `JetBrains/kotlin` directories a corpus descriptor reads its cases from. */
export function upstreamSuites(descriptor) {
  return descriptor
    .split("\n")
    .map((line) => /^upstream\s*=\s*(\S+)\s*$/.exec(line)?.[1])
    .filter(Boolean);
}

/** The supported releases of the `kotlin-versions` manifest, newest first. */
export function supportedReleases(manifest) {
  return manifest
    .split("\n")
    .filter((line) => line.trim() !== "" && !line.startsWith("#"))
    .map((line) => line.trim().split(/\s+/)[0])
    .sort((a, b) => compareKotlinVersions(b, a));
}

/** Per plugin, its suite's directories; none for a plugin without a box suite. */
export function readPluginSuites(ids, dir = root) {
  return new Map(
    ids.map((id) => {
      const descriptor = join(dir, "src", "plugins", id, "boxes", "corpus.txt");
      return [id, existsSync(descriptor) ? upstreamSuites(readFileSync(descriptor, "utf8")) : []];
    }),
  );
}

export function readSupportedReleases(dir = root) {
  return supportedReleases(readFileSync(join(dir, "kotlin-versions"), "utf8"));
}

export const suiteUrl = (path, release) => `https://github.com/JetBrains/kotlin/tree/v${release}/${path}`;
