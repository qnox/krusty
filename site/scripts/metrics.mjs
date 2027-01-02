// Reads the inputs of the public metrics page (/metrics/) from one directory and turns them into the
// page's data. The `pages` workflow fills the directory each night (see .github/workflows/pages.yml):
//
//   ci-run.json                                   the master `ci` run the box reports come from:
//                                                 {"databaseId", "headSha", "createdAt", "url"}
//   box/pct-<kotlin>/pct.txt                      JVM case report      "<pct> <passed> <applicable>"
//   box/jvm-byte-equality-<kotlin>/jvm-byte-equality.txt
//                                                 JVM byte report      "<pct> <matched> <total>"
//   box/native-pct-<kotlin>/native-pct.txt        Native case report   "<pct> <passed> <applicable>"
//   box/plugin-pct-<kotlin>/plugins.txt           plugin corpora, one line per plugin and lane:
//                                                 "<plugin> <lane> <passed> <applicable> <identical>"
//   box/plugin-pct-<kotlin>/costs.txt             master runs only: compile cost of the identical cases,
//                                                 "<plugin> <lane> <cases> <krusty ms> <kotlinc ms>
//                                                 <krusty MiB> <kotlinc MiB>"
//   corpus/runs/<run id>/run.json                 one nightly `oss corpus` run on master:
//                                                 {"databaseId", "headSha", "createdAt", "url", "conclusion"}
//   corpus/runs/<run id>/summary.json             that run's `summary` artifact (summarize.py --json);
//                                                 a run without it (an older artifact) is left out
//   corpus/runs/<run id>/projects.tsv             scripts/oss-corpus/projects.tsv at the run's commit
//   corpus/runs/<run id>/patches.txt              the names in scripts/oss-corpus/patches/ at that commit
//   coverage-baseline.json                        the coverage gate's recorded floor
//
// Every input is optional: one that is absent is reported as not measured, never guessed. One that
// is present but malformed throws, so a broken producer stops the deploy instead of publishing a
// wrong number.
//
//   node scripts/metrics.mjs INPUT_DIRECTORY     prints the collected data as JSON
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

// The box report kinds: artifact prefix, file name, and the names of the two counts
// (scripts/conformance-report.sh).
const BOX_REPORTS = {
  jvm: { prefix: "pct-", file: "pct.txt", count: "passed", of: "applicable" },
  bytes: { prefix: "jvm-byte-equality-", file: "jvm-byte-equality.txt", count: "matched", of: "total" },
  native: { prefix: "native-pct-", file: "native-pct.txt", count: "passed", of: "applicable" },
};

const KOTLIN_VERSION = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

/** One box report line, validated as scripts/conformance-report.sh validates it. */
export function parseBoxReport(text, path) {
  const match = /^(0|[1-9]\d{0,2})\.(\d) (0|[1-9]\d{0,14}) (0|[1-9]\d{0,14})$/.exec(text.trim());
  if (!match) throw new Error(`${path}: not a "<pct> <count> <of>" report: ${JSON.stringify(text)}`);
  const count = Number(match[3]);
  const of = Number(match[4]);
  const tenths = of === 0 ? 0 : Math.floor((count * 1000) / of);
  if (count > of || tenths !== Number(match[1]) * 10 + Number(match[2])) {
    throw new Error(`${path}: percentage does not match ${count}/${of}`);
  }
  return { count, of };
}

/** Exact Kotlin version order: numeric release, then a prerelease before its release. */
export function compareKotlinVersions(a, b) {
  const [ra, pa] = a.split(/-(.*)/s);
  const [rb, pb] = b.split(/-(.*)/s);
  const xa = ra.split(".").map(Number);
  const xb = rb.split(".").map(Number);
  for (let i = 0; i < 3; i++) if (xa[i] !== xb[i]) return xa[i] - xb[i];
  if (pa === pb) return 0;
  if (pa === undefined) return 1;
  if (pb === undefined) return -1;
  return pa < pb ? -1 : 1;
}

/**
 * The compiler plugins the plugin table lists, in order: the corpus's plugin name and the name
 * shown. A report that names another plugin stops the build, so a new corpus gets its row.
 */
export const PLUGINS = [
  ["serialization", "kotlinx.serialization"],
  ["allopen", "all-open"],
  ["noarg", "no-arg"],
  ["sam-with-receiver", "sam-with-receiver"],
  ["assignment", "assignment"],
  ["powerassert", "Power-Assert"],
  ["atomicfu", "atomicfu"],
  ["compose", "Compose"],
  ["parcelize", "Parcelize"],
];

/**
 * What compiled a corpus's cases: krusty's own implementation of the plugin, or the plugin's jar
 * running in krusty's plugin host.
 */
const PLUGIN_LANES = ["rewrite", "host"];

/** The plugin corpus report: per plugin and lane, its passing and byte-identical cases. */
export function parsePluginReport(text, path) {
  const known = new Set(PLUGINS.map(([id]) => id));
  const seen = new Set();
  return text
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => {
      const match = /^([a-z0-9-]+) ([a-z]+) (\d{1,9}) (\d{1,9}) (\d{1,9})$/.exec(line);
      if (!match) throw new Error(`${path}: not a plugin line: ${JSON.stringify(line)}`);
      const [, plugin, lane] = match;
      const [passed, applicable, identical] = match.slice(3).map(Number);
      if (!known.has(plugin)) throw new Error(`${path}: unknown plugin ${plugin}`);
      if (!PLUGIN_LANES.includes(lane)) throw new Error(`${path}: unknown lane ${lane}`);
      if (seen.has(`${plugin} ${lane}`)) throw new Error(`${path}: ${plugin} ${lane} listed twice`);
      seen.add(`${plugin} ${lane}`);
      if (passed > applicable || identical > passed) throw new Error(`${path}: ${plugin}: counts do not fit`);
      return { plugin, lane, passed, applicable, identical };
    });
}

/** The plugin cost report: per plugin and lane, both compilers' time and peak memory. */
export function parsePluginCosts(text, path) {
  const known = new Set(PLUGINS.map(([id]) => id));
  const seen = new Set();
  return text
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => {
      const match = /^([a-z0-9-]+) ([a-z]+) (\d{1,9}) (\d{1,9}) (\d{1,9}) (\d{1,9}) (\d{1,9})$/.exec(line);
      if (!match) throw new Error(`${path}: not a cost line: ${JSON.stringify(line)}`);
      const [, plugin, lane] = match;
      const [cases, krustyMs, kotlincMs, krustyMib, kotlincMib] = match.slice(3).map(Number);
      if (!known.has(plugin)) throw new Error(`${path}: unknown plugin ${plugin}`);
      if (!PLUGIN_LANES.includes(lane)) throw new Error(`${path}: unknown lane ${lane}`);
      if (seen.has(`${plugin} ${lane}`)) throw new Error(`${path}: ${plugin} ${lane} listed twice`);
      seen.add(`${plugin} ${lane}`);
      return { plugin, lane, cases, krustyMs, kotlincMs, krustyMib, kotlincMib };
    });
}

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch (error) {
    throw new Error(`${path}: ${error.message}`);
  }
}

function box(dir) {
  const reports = join(dir, "box");
  if (!existsSync(join(dir, "ci-run.json")) || !existsSync(reports)) return null;
  const run = readJson(join(dir, "ci-run.json"));
  for (const key of ["headSha", "createdAt", "url"]) {
    if (typeof run[key] !== "string") throw new Error(`ci-run.json: missing ${key}`);
  }
  const versions = new Map();
  const entry = (version) => {
    if (!versions.has(version)) versions.set(version, { version, jvm: null, bytes: null, native: null, plugins: null, pluginCosts: null });
    return versions.get(version);
  };
  for (const artifact of readdirSync(reports)) {
    if (artifact.startsWith("plugin-pct-")) {
      const version = artifact.slice("plugin-pct-".length);
      if (!KOTLIN_VERSION.test(version)) throw new Error(`box/${artifact}: not a box report artifact`);
      const path = join(reports, artifact, "plugins.txt");
      entry(version).plugins = parsePluginReport(readFileSync(path, "utf8"), path);
      const costs = join(reports, artifact, "costs.txt");
      if (existsSync(costs)) entry(version).pluginCosts = parsePluginCosts(readFileSync(costs, "utf8"), costs);
      continue;
    }
    const [kind, spec] = Object.entries(BOX_REPORTS).find(([, s]) => artifact.startsWith(s.prefix)) ?? [];
    const version = spec && artifact.slice(spec.prefix.length);
    if (!spec || !KOTLIN_VERSION.test(version)) throw new Error(`box/${artifact}: not a box report artifact`);
    const path = join(reports, artifact, spec.file);
    const { count, of } = parseBoxReport(readFileSync(path, "utf8"), path);
    entry(version)[kind] = { [spec.count]: count, [spec.of]: of };
  }
  if (versions.size === 0) return null;
  return {
    run: { commit: run.headSha, date: run.createdAt, url: run.url },
    versions: [...versions.values()].sort((a, b) => compareKotlinVersions(b.version, a.version)),
  };
}

/**
 * Why the compilations krusty did not build were not built, from the per-compilation rows:
 * left to kotlinc (the Gradle plugin found a plugin or argument krusty does not implement and let
 * kotlinc compile it), failed (krusty reported an error), or not run (a task it depends on failed).
 * Null for a result without rows.
 */
function notBuilt(p) {
  if (!Array.isArray(p.rows)) return null;
  const out = { leftToKotlinc: 0, failed: 0, notRun: 0 };
  for (const row of p.rows) {
    if (row.built) continue;
    if (row.fallback) out.leftToKotlinc += 1;
    else if (typeof row.error === "string" && row.error.startsWith("not run:")) out.notRun += 1;
    else out.failed += 1;
  }
  return out;
}

const PROJECTS_TSV = "scripts/oss-corpus/projects.tsv";
const PATCHES = "scripts/oss-corpus/patches";

/**
 * What the corpus builds, from projects.tsv at the measured commit: per project, the upstream
 * repository and pinned commit, the Kotlin version pin, and the krusty-side patch applied after
 * checkout (a path in this repository at the measured commit), or null without one.
 */
const LANE = /^(?:lsp|compile|compile,lsp)$/;

/** A row is built by the corpus unless its last field is a lane token that omits `compile`. */
export function builtByCorpus(fields) {
  const lane = LANE.test(fields.at(-1)) ? fields.at(-1) : "compile,lsp";
  return lane.split(",").includes("compile");
}

export function corpusSources(tsv, patches, path) {
  const out = new Map();
  for (const line of tsv.split("\n")) {
    if (line.trim() === "" || line.startsWith("#")) continue;
    const fields = line.split("\t");
    if (!builtByCorpus(fields)) continue;
    const [name, url, commit, , , pin] = fields;
    if (!name || !url || !/^[0-9a-f]{40}$/.test(commit ?? "") || !pin) throw new Error(`${path}: not a project line: ${JSON.stringify(line)}`);
    out.set(name, {
      url: url.replace(/\.git$/, ""),
      commit,
      kotlinPin: pin === "-" ? null : pin,
      patch: patches.has(`${name}.patch`) ? `${PATCHES}/${name}.patch` : null,
    });
  }
  return out;
}

function corpusProject(p, path, measured, source) {
  const cost = (side) => {
    const c = p.cost?.[side];
    if (!c) return null;
    return {
      // The whole build's exit status; null for results recorded before the corpus kept it.
      exit: Number.isInteger(c.exit) ? c.exit : null,
      builtCompileSeconds: c.built_compile_seconds,
      compileSeconds: c.compile_seconds,
      wallSeconds: c.wall_seconds,
      cpuSeconds: c.cpu_seconds,
      // The compiler's own peak: the Kotlin daemon in the reference build, krusty in the other.
      compilerPeakRssMb: side === "kotlinc" ? c.peak_rss_mb.kotlin_daemon : c.peak_rss_mb.krusty,
      buildPeakRssMb: c.peak_rss_mb.total,
    };
  };
  for (const key of ["reference_exit", "compilations", "built", "classes", "identical"]) {
    if (!Number.isInteger(p[key])) throw new Error(`${path}: ${p.name}: missing ${key}`);
  }
  const project = {
    name: p.name,
    stars: p.stars ?? null,
    kotlinLoc: p.loc?.kotlin ?? null,
    // The reference build's own exit status. A failed one is reported as failed, not as a
    // project krusty matched or missed: the classes it left are all the comparison has.
    referenceExit: p.reference_exit,
    referenceBuild: p.reference_exit === 0 ? "ok" : `failed (exit ${p.reference_exit})`,
    compilations: p.compilations,
    built: p.built,
    classes: p.classes,
    identical: p.identical,
    measured,
    // What the run built; null when the run's project list does not name it.
    source,
    notBuilt: notBuilt(p),
    cost: { kotlinc: cost("kotlinc"), krusty: cost("krusty") },
  };
  project.wholeBuildsComparable = wholeBuildsComparable(project, p.reference_exit);
  return project;
}

/**
 * Whether the two whole builds of a project did the same work, so their wall time and memory can be
 * compared: both Gradle builds succeeded, and krusty built at least one compilation and failed or
 * skipped none (a compilation left to kotlinc is compiled in both builds). False when they did not;
 * null when a result recorded before the corpus kept the build exit statuses cannot tell.
 */
export function wholeBuildsComparable(project, referenceExit) {
  const { kotlinc, krusty } = project.cost;
  if (!kotlinc || !krusty || referenceExit !== 0 || project.built === 0) return false;
  if (project.notBuilt === null) return null;
  if (project.notBuilt.failed > 0 || project.notBuilt.notRun > 0) return false;
  if (kotlinc.exit === null || krusty.exit === null) return null;
  return kotlinc.exit === 0 && krusty.exit === 0;
}

const sum = (projects, key) => projects.reduce((total, p) => total + p[key], 0);

/** One corpus run: its identity, and every project record its summary artifact holds. */
function corpusRun(dir, id) {
  const at = (file) => join(dir, id, file);
  const run = readJson(at("run.json"));
  for (const key of ["headSha", "createdAt", "url", "conclusion"]) {
    if (typeof run[key] !== "string") throw new Error(`${at("run.json")}: missing ${key}`);
  }
  if (String(run.databaseId) !== id) throw new Error(`${at("run.json")}: not run ${id}`);
  const measured = { run: run.url, commit: run.headSha, date: run.createdAt, conclusion: run.conclusion };
  const summary = readJson(at("summary.json"));
  if (!Array.isArray(summary.projects)) throw new Error(`${at("summary.json")}: no projects`);
  const listed = existsSync(at("projects.tsv"))
    ? corpusSources(
        readFileSync(at("projects.tsv"), "utf8"),
        new Set(existsSync(at("patches.txt")) ? readFileSync(at("patches.txt"), "utf8").split("\n").filter(Boolean) : []),
        at("projects.tsv"),
      )
    : null;
  const projects = summary.projects.map((p) => corpusProject(p, at("summary.json"), measured, listed?.get(p.name) ?? null));
  return {
    measured,
    projects,
    roots: corpusRoots(summary.projects),
    // The summary's own records, for the comparison with the next run; never published.
    records: summary.projects,
    // Listed projects the run has no result for: their job failed before it compared anything.
    // Null when the run's project list was not read.
    noResult: listed ? [...listed.keys()].filter((name) => !projects.some((p) => p.name === name)) : null,
    listed: listed ? listed.size : null,
  };
}

/** One line per corpus run, in the order given: the sums over the projects the run measured. */
export function corpusHistory(runs) {
  return runs
    .map(({ measured, projects }) => ({
      date: measured.date.slice(0, 10),
      commit: measured.commit,
      run: measured.run,
      projects: projects.length,
      built: sum(projects, "built"),
      compilations: sum(projects, "compilations"),
      identical: sum(projects, "identical"),
      classes: sum(projects, "classes"),
    }));
}

/**
 * The failed tasks of a run's krusty builds that kept compilations from running, across its
 * projects, most compilations first. A project measured before the corpus traced them has none.
 */
export function corpusRoots(records) {
  return records
    .flatMap((p) => (Array.isArray(p.roots) ? p.roots : []).map((r) => ({ project: p.name, task: r.task, error: r.error ?? null, blocked: r.blocked })))
    .filter((r) => Number.isInteger(r.blocked) && r.blocked > 0)
    .sort((a, b) => b.blocked - a.blocked || a.project.toLowerCase().localeCompare(b.project.toLowerCase()) || a.task.localeCompare(b.task));
}

/** Why a compilation krusty did not build was missed: its error, or what left it to kotlinc. */
const missReason = (row) => row.error ?? (row.fallback ? `left to kotlinc: ${row.fallback}` : "krusty wrote no class");

/**
 * What changed from one corpus run to the next: every project measured by either run whose
 * compilations built, identical classes or built compilations changed, with the compilations
 * krusty no longer builds (and why) and the ones it now builds, also a compilation the previous run
 * did not list. A project only one run measured is
 * `new` or `not measured`.
 */
export function corpusChanges(previous, latest) {
  const before = new Map(previous.records.map((p) => [p.name, p]));
  const now = new Map(latest.records.map((p) => [p.name, p]));
  const names = [...new Set([...before.keys(), ...now.keys()])].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
  const projects = [];
  for (const name of names) {
    const p = now.get(name);
    const q = before.get(name);
    const was = new Map((q?.rows ?? []).filter((r) => typeof r.task === "string").map((r) => [r.task, r.built]));
    const rows = (p?.rows ?? []).filter((r) => typeof r.task === "string");
    const lost = q && p ? rows.filter((r) => !r.built && was.get(r.task)).map((r) => ({ task: r.task, reason: missReason(r) })) : [];
    const gained = q && p ? rows.filter((r) => r.built && !was.get(r.task)).map((r) => r.task) : [];
    const same = q && p && q.built === p.built && q.identical === p.identical && q.compilations === p.compilations && q.classes === p.classes;
    if (same && lost.length === 0 && gained.length === 0) continue;
    const latestOf = p ?? q;
    projects.push({
      name,
      status: !q ? "new" : !p ? "not measured" : "changed",
      built: [q?.built ?? null, p?.built ?? null],
      compilations: latestOf.compilations,
      identical: [q?.identical ?? null, p?.identical ?? null],
      classes: latestOf.classes,
      lost,
      gained,
    });
  }
  return { since: previous.measured, projects };
}

function corpus(dir) {
  const runsDir = join(dir, "corpus", "runs");
  if (!existsSync(runsDir)) return null;
  // A run whose summary artifact predates summary.json (it held only summary.md) has no
  // per-project records: it is left out like a run whose artifact expired.
  const runs = readdirSync(runsDir)
    .filter((id) => existsSync(join(runsDir, id, "summary.json")))
    .map((id) => corpusRun(runsDir, id));
  if (runs.length === 0) return null;
  runs.sort((a, b) => (a.measured.date < b.measured.date ? -1 : a.measured.date > b.measured.date ? 1 : 0));
  const latest = runs[runs.length - 1];
  const { projects } = latest;
  return {
    measured: latest.measured,
    projects,
    noResult: latest.noResult,
    listed: latest.listed,
    roots: latest.roots,
    total: { compilations: sum(projects, "compilations"), built: sum(projects, "built"), classes: sum(projects, "classes"), identical: sum(projects, "identical") },
    history: corpusHistory(runs),
    // What changed since the run before the newest; null with only one run kept.
    changes: runs.length > 1 ? corpusChanges(runs[runs.length - 2], latest) : null,
  };
}

function coverage(dir) {
  const path = join(dir, "coverage-baseline.json");
  if (!existsSync(path)) return null;
  const baseline = readJson(path);
  const out = {};
  for (const kind of ["lines", "functions", "regions", "branches"]) {
    const { covered, count } = baseline[kind] ?? {};
    if (!Number.isInteger(covered) || !Number.isInteger(count)) throw new Error(`${path}: missing ${kind}`);
    out[kind] = { covered, count };
  }
  return out;
}

/** The page's data from INPUT_DIRECTORY; a missing directory yields only unmeasured sections. */
export function collectMetrics(dir) {
  const present = dir !== undefined && dir !== "" && existsSync(dir);
  return {
    box: present ? box(dir) : null,
    corpus: present ? corpus(dir) : null,
    coverage: present ? coverage(dir) : null,
  };
}

if (import.meta.url === `file://${process.argv[1]}`) {
  if (process.argv.length !== 3) {
    console.error("usage: node scripts/metrics.mjs INPUT_DIRECTORY");
    process.exit(2);
  }
  console.log(JSON.stringify(collectMetrics(process.argv[2]), null, 1));
}
