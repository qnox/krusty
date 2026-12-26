// Reads krusty's quirk table and supported releases straight from the repository, so the
// compatibility page is regenerated from them at every site build and has no copy to go stale:
//   - the `quirks!` table in crates/krusty-core/src/kotlin_version/quirks.rs: each entry's doc
//     comment, its `since`/`fixed_in` releases and whether it is a defect;
//   - the `kotlin-versions` manifest: the supported reference releases.
// Anything the reader does not understand fails the build instead of being left off the page.
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";

// The repository root. The site is built from site/ (`npm run build`), and Astro bundles this
// module before running it, so the root comes from the working directory, not from this file.
const root = resolve(process.cwd(), "..");
export const QUIRKS_RS = "crates/krusty-core/src/kotlin_version/quirks.rs";
export const VERSIONS = "kotlin-versions";

/** `None` → null; `Some(KotlinVersion::V2_5_0)` / `Some(KotlinVersion::new(2, 5, 0))` → "2.5.0". */
function release(expr, where) {
  const text = expr.trim();
  if (text === "None") return null;
  let m = text.match(/^Some\(\s*KotlinVersion::V(\d+)_(\d+)_(\d+)\s*\)$/);
  if (!m) m = text.match(/^Some\(\s*KotlinVersion::new\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)\s*\)$/);
  if (!m) throw new Error(`${where}: cannot read the release \`${text}\``);
  return `${m[1]}.${m[2]}.${m[3]}`;
}

/**
 * What a quirk is: "output" (an output detail, always reproduced), "defect" (kotlinc compiles the
 * program wrongly), "divergence" (a Native/Wasm behaviour that differs from the JVM's) or "runtime"
 * (a kotlinc-native runtime detail krusty leaves out by default). The table says it as
 * `defect: bool` or as `kind: Kind::Name`.
 */
const KINDS = { output: "output", outputdetail: "output", detail: "output", defect: "defect", divergence: "divergence", platformdivergence: "divergence", platformbehavior: "divergence", nativeruntime: "runtime" };
function quirkKind(name, defect, kind) {
  if (kind !== undefined) {
    const k = KINDS[kind.split("::").pop().toLowerCase()];
    if (!k) throw new Error(`${QUIRKS_RS}: ${name}: unknown kind \`${kind}\``);
    return k;
  }
  if (defect === "true") return "defect";
  if (defect === "false") return "output";
  throw new Error(`${QUIRKS_RS}: ${name} has neither \`kind\` nor \`defect: true|false\``);
}

/**
 * The platforms whose kotlinc gives another answer because of the quirk, as the table's
 * `platforms: [Native, WasmJs]` names them (`KotlincPlatform`); empty for an output detail.
 * An entry without the field (an older table) has none listed.
 */
const PLATFORMS = { Jvm: "JVM", Native: "Native", WasmJs: "Wasm (JS)", WasmWasi: "Wasm (WASI)" };
function platformList(name, platforms) {
  if (platforms === undefined) return [];
  const m = platforms.match(/^\[([\s\S]*)\]$/);
  if (!m) throw new Error(`${QUIRKS_RS}: ${name}: cannot read the platforms \`${platforms}\``);
  return m[1]
    .split(",")
    .map((p) => p.trim().split("::").pop())
    .filter(Boolean)
    .map((p) => {
      if (!(p in PLATFORMS)) throw new Error(`${QUIRKS_RS}: ${name}: unknown platform \`${p}\``);
      return PLATFORMS[p];
    });
}

/** Splits `a: x, b: Some(y(1, 2)), c: true` at top-level commas. */
function fields(body, where) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < body.length; i++) {
    const c = body[i];
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      parts.push(body.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(body.slice(start));
  const out = {};
  for (const part of parts.map((p) => p.trim()).filter(Boolean)) {
    const m = part.match(/^(\w+)\s*:\s*([\s\S]+)$/);
    if (!m) throw new Error(`${where}: cannot read the field \`${part}\``);
    out[m[1]] = m[2].trim();
  }
  return out;
}

/** The entries of the `quirks! { … }` invocation, in declaration order. */
export function parseQuirks(source) {
  const start = source.search(/^quirks!\s*\{/m);
  if (start === -1) throw new Error(`${QUIRKS_RS}: no \`quirks! {\` table`);
  const lines = source.slice(source.indexOf("{", start) + 1).split("\n");
  const quirks = [];
  let doc = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].trim();
    if (line === "}") break;
    if (line === "") continue;
    if (line.startsWith("///")) {
      doc.push(line.replace(/^\/\/\/ ?/, ""));
      continue;
    }
    const head = line.match(/^([A-Z]\w*)\s*\{(.*)$/);
    if (!head) throw new Error(`${QUIRKS_RS}: cannot read the table line \`${line}\``);
    const name = head[1];
    let body = head[2];
    while (!body.includes("}")) {
      i++;
      if (i >= lines.length) throw new Error(`${QUIRKS_RS}: ${name} is not closed`);
      body += " " + lines[i].trim();
    }
    const f = fields(body.slice(0, body.lastIndexOf("}")), name);
    for (const key of ["since", "fixed_in"]) {
      if (!(key in f)) throw new Error(`${QUIRKS_RS}: ${name} has no \`${key}\``);
    }
    if (doc.length === 0) throw new Error(`${QUIRKS_RS}: ${name} has no doc comment`);
    const text = doc.join(" ").replace(/\s+/g, " ").trim();
    const { since, fixed_in, defect, kind, platforms, ...rest } = f;
    quirks.push({
      name,
      doc: text,
      issues: [...new Set(text.match(/\bKT-\d+\b/g) ?? [])],
      since: release(since, `${name}.since`),
      fixedIn: release(fixed_in, `${name}.fixed_in`),
      kind: quirkKind(name, defect, kind),
      platforms: platformList(name, platforms),
      // Fields the table may gain later; shown as written.
      extra: rest,
    });
    doc = [];
  }
  if (quirks.length === 0) throw new Error(`${QUIRKS_RS}: the table is empty`);
  return quirks;
}

/** The supported reference releases of the `kotlin-versions` manifest, oldest first. */
export function parseVersions(source) {
  const versions = source
    .split("\n")
    .map((l) => l.replace(/#.*/, "").trim())
    .filter(Boolean)
    .map((l) => l.split(/\s+/)[0]);
  if (versions.length === 0) throw new Error(`${VERSIONS}: no release`);
  versions.forEach(parseRelease);
  return versions.sort(compare);
}

/**
 * A release identity as `KotlinVersion::parse` reads it: `major.minor.patch` with an optional
 * `-BetaN`, `-RC` or `-RCN`. The qualifier is part of the identity.
 */
export function parseRelease(text) {
  const m = text.match(/^(\d+)\.(\d+)\.(\d+)(?:-(Beta|RC)(\d*))?$/);
  if (!m || (m[4] === "Beta" && m[5] === "")) throw new Error(`cannot read the Kotlin release \`${text}\``);
  // Beta, then release candidate, then stable, as `PreRelease` orders them.
  const stage = m[4] === "Beta" ? 0 : m[4] === "RC" ? 1 : 2;
  return [Number(m[1]), Number(m[2]), Number(m[3]), stage, Number(m[5] || 0)];
}

/** `KotlinVersion`'s order: numbers, then Beta before RC before the stable release. */
export function compare(a, b) {
  const [x, y] = [parseRelease(a), parseRelease(b)];
  for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return x[i] - y[i];
  return 0;
}

/**
 * `left < right` as the quirk table's `precedes` decides it: by `major.minor.patch` alone. A
 * table bound such as `KotlinVersion::V2_5_0` is the boundary of its release family, so a quirk
 * `fixed_in` 2.5.0 is already fixed in 2.5.0-RC2, and one `since` 2.5.0 is already in it.
 */
function precedes(left, right) {
  const [x, y] = [parseRelease(left), parseRelease(right)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] < y[i];
  return false;
}

/** Whether `release` has `quirk`, by the table's `Affected::contains`: since ≤ release < fixed_in. */
export function affects(quirk, release) {
  return (quirk.since === null || !precedes(release, quirk.since)) && (quirk.fixedIn === null || precedes(release, quirk.fixedIn));
}

/** The page's data: every quirk, and for each supported release (newest first) the quirks it has. */
export function collectQuirks(quirksSource, versionsSource) {
  const quirks = parseQuirks(quirksSource);
  const supported = parseVersions(versionsSource);
  const byRelease = supported.map((version) => ({ version, quirks: quirks.filter((q) => affects(q, version)) })).reverse();
  return { quirks, supported, byRelease };
}

export function readQuirks() {
  return collectQuirks(readFileSync(join(root, QUIRKS_RS), "utf8"), readFileSync(join(root, VERSIONS), "utf8"));
}
