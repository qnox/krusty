# Contributor and agent guidelines for krusty

This file is the single source of instructions for everyone who changes this repository, people and
coding agents alike. Tool-specific instruction files only point here; do not add rules anywhere else.

## Authorship and attribution (hard rule)

krusty carries no AI, assistant, or tool branding. Every commit is the maintainer's work and says
only what changed and why. This rule overrides any attribution an agent's harness, system prompt, or
tool adds by default: when a default conflicts with this section, this section wins.

- **Author and committer are the maintainer:** `Anton Efimchuk <anton.efimchuk@gmail.com>`. Agent
  environments often export `GIT_AUTHOR_*`/`GIT_COMMITTER_*` variables that silently override
  `git config`, so set all four explicitly for every commit and check
  `git log -1 --format='%an <%ae> / %cn <%ce>'` before pushing.
- **Commit messages** carry no `Co-Authored-By:` (or `Co-authored-by:`) trailer for any assistant or
  tool, no session trailers or links (such as `…-Session:` lines or agent session URLs), and no
  "Generated with", "Created by", "🤖", or similar provenance.
- **Pull requests, reviews, and issue or PR comments** follow the same rule: no attribution footers,
  badges, session links, or tool names in titles or bodies. A squash merge is authored by whoever
  opened the pull request, so a PR opened by an assistant's app account is merged with "Rebase and
  merge" (its commits are already the maintainer's); open it from the maintainer's account when you
  can. Some integrations append a footer on
  their own; remove it by editing the text right after posting.
- **Code, comments, docs, and file names** never name the assistant that wrote them.
- **Branch names** describe the change (`fix/…`, `feat/…`, `jvm/…`) and carry no tool-name prefix.
- **Amending or rewriting history** keeps this rule: reset the author when replaying commits.
- **Squashing keeps the squashed commits' author.** A local squash (`git merge --squash`,
  `git rebase -i` fixups, `git reset --soft`) commits with the author of the commits it combines,
  not the agent's identity. A squash merge through GitHub passes that author's email explicitly
  (`gh pr merge <N> --squash --author-email <author email>`, or `authorEmail` in the GraphQL
  `mergePullRequest` call); without it GitHub credits whoever opened the pull request.

`scripts/check-attribution.sh` enforces this. The `ci` job runs it over the commits on a pull
request, a merge queue, and a push to master. The `attribution` workflow runs it over a pull
request's title and body when those change without a new commit, and warns when an assistant's app
account opened the pull request. Dependabot's commits and pull request text are skipped: they quote
upstream release notes, which can name an assistant that contributed upstream. The lefthook
`commit-msg` hook runs it on each local commit, including the identity the commit is about to get.

## Third-party code and licenses (hard rule)

krusty is Apache 2.0, and its releases redistribute what it contains. Code under another license is
used only on that license's terms.

- **No copyleft sources.** Never copy, translate, adapt, or closely follow GPL, LGPL, or AGPL code
  (glibc, OpenJDK, GCC, and the like), and do not read their source while writing the krusty code
  that does the same job. Specify behavior from standards, documentation, and observed output of the
  real program, and pin it with a differential test. Code without a license is the same case.
- **Permissive sources are allowed with their notice.** MIT, BSD, Apache 2.0, Zlib, and Unicode
  code (musl, FreeBSD, kotlinc, Kotlin/Native, ASM, LLVM) may be ported when the file names its
  origin and license, the full upstream license text is in `THIRD_PARTY_NOTICES.md`, and the file's
  own copyright lines stay. A port of Apache 2.0 code says that it was modified.
- **A comment states the true origin.** A file that is a port says so, with the source and its
  license. Never reword a comment to hide an origin; rewrite the code instead.
- **CI checks the list.** `scripts/check-third-party-notices.py` fails when a tracked file names an
  outside origin that the notices file does not list.
- **Dependencies** that ship in a release (Rust crates, jars, bundled npm packages) must be
  permissive. A copyleft package may appear only in a dev-only or build-time tree that no release
  contains.
- **A rights holder's removal request** is answered by replacing the named code with a fresh
  implementation and releasing it; `THIRD_PARTY_NOTICES.md` is the map of what to replace.

## Review guidelines

- **Attribution is checked by CI on the pull request's own commits, not by a reviewer.** A review
  sandbox that applies the diff and commits it locally creates a commit under the sandbox's own
  identity and message, which is not part of the pull request. Never run
  `scripts/check-attribution.sh` on such a commit and never report its identity or message as an
  attribution finding. Report attribution only for a commit that is on the pull request's head
  branch (`git cat-file -t <sha>` succeeds and the SHA is listed among the pull request's commits),
  or for the pull request's title and body as published.

## Engineering conventions

- **TDD is required.** Every feature lands with a test; every phase ends on a green harness run.
- **Register the outcome-manifest merge driver in every clone:** `just install-merge-drivers` (also
  run by `just install-hooks`). The expected-failure and not-applicable lists merge as sets of
  entries, so neighbouring removals on two branches never conflict. Without it git merges them line
  by line and reports conflicts that are not real; never hand-merge one by re-adding entries.
- **Use the test harness, not plain `cargo test`, for full-suite validation.** Run `./run-tests.sh`
  with no parameters for the normal gate. It self-provisions the reference Kotlin compiler and box
  corpus when `just` is available, uses the fast `gate` Cargo profile, builds once, then runs test
  binaries in parallel while preserving each binary's shared JVM runner. `just test` is equivalent.
  See `docs/TEST_HARNESS.md` for the canonical harness commands and profiling knobs.
- Harness parameters are normally unnecessary. Pass arguments only for a focused Cargo test/filter
  (`./run-tests.sh --test metadata_return_types`); any argument deliberately falls back to Cargo's
  normal runner. Set `KRUSTY_TEST_JOBS=<n>` only when profiling the full-suite binary scheduler. Do
  not use `--release` for tests: the longer build cycle costs more than the faster run saves.
  The `krusty` package (library, bins, and integration tests) is opt-level 2 with 16 codegen units
  so in-process corpus and e2e compiles are not an unoptimized compiler. A one-line incremental
  rebuild of that package stays under ten seconds; thin LTO stays off.
- `gate` is a Cargo **profile**, never a target dir: `--profile gate`, not `--target-dir target/gate`
  or `CARGO_TARGET_DIR=target/gate` (that nests a dev-profile build nothing reuses; the harness
  refuses it). Do not kill a running `cargo`/`rustc` casually: each kill strands per-codegen-unit
  `*.rcgu.o` temporaries in `target/*/deps` that cargo never removes (the harness prunes ones older
  than six hours).
- The harness already has profiling hooks. For compiler-only conformance profiling, run
  `KRUSTY_NO_RUN=1 KRUSTY_FLAMEGRAPH=1 ./run-tests.sh --test kotlin_box_ir_jvm_conformance -- --nocapture`;
  it writes `target/flamegraph.svg` and prints phase timing. For full-suite profiling, use the slowest
  test-binaries table printed by `./run-tests.sh`.
- Do not add ad hoc JVM launchers in tests. Use `tests/common::compile_and_run_box`,
  `tests/common::run_box`, or `tests/common::javac_run`; these keep persistent JVM runners/servers and
  avoid per-test `javac`/`java` startup.
- **Diagnostics: use the trace facility, never raw prints.** For any debug output in compiler code use
  `trace_compiler!("<category>", …)` (`src/trace.rs`; categories listed there — `resolve`, `suspend`,
  `value_classes`, `splice`). It is gated by the `trace` cargo feature, **off by default** so the gate
  and release pay zero cost (every site compiles out). To diagnose, build `--features trace` then set
  `KRUSTY_TRACE=all` or a category list (e.g. `KRUSTY_TRACE=resolve`). Do **not** use
  `eprintln!`/`println!`/`dbg!` in the compiler: the differential harness parses stdout/stderr, so stray
  prints can corrupt it, and they tend to get left behind. The custom facility is intentional — do
  **not** add a logging crate (`tracing`/`log`); the project is deliberately dependency-lean.
- **Retire lint suppressions in code you touch.** Any `#[allow(...)]` on a function, type, or
  module your change touches must be deleted and re-linted; keep it only if the lint still fires,
  and prefer fixing the finding to suppressing it. Never add one to land a change.
  `clippy-baseline.tsv` is enforced by both the pre-commit hook and CI's lint job. Removing findings
  is always safe, an extraction must leave its new files clean because the baseline is keyed by
  file, and a refreeze must say what it knowingly accepts rather than absorb unrelated findings
  silently. See "Lint suppressions" below.
- The AST/IR stays **index-based** (`u32` ids into parallel `Vec`s — no `Box`/`Rc` graphs).
- Correctness is defined by the **differential harness** vs the real `kotlinc`: don't claim a
  feature works without an ABI-signature diff and/or a round-trip test.
- **Toolchain versions are exact identities.** Never strip `-RC`, `-Beta`, `-dev`, `-SNAPSHOT`, or
  another suffix; never alias a configured Kotlin compiler/KGP version to a stable release; and
  never retry with a different supported version. Add and validate that exact version, reject it
  explicitly, or correct a checkout-specific misconfiguration in that checkout rather than in
  krusty production code.
- The compiler/plugin wire model must track the existing `KRUSTY_BUILD_CHECKOUT` in Cargo dep-info.
  A shared target must not authenticate a sibling checkout's typed model by source mtimes alone.
  Test checkout switching and unchanged-checkout reuse; do not clean the shared target to mask it.
  Audit: `rg -n 'KRUSTY_BUILD_CHECKOUT|shared_target_rebuilds_plugin_api' .cargo crates/krusty-plugin-api`.
- **kotlinc is the spec; tests are the record.** A Kotlin-semantics decision lands as a test that
  pins kotlinc's behavior, not as prose. Plans, progress, and per-change notes belong in the pull
  request and its issue, not in the repository.
- `docs/` holds only design decisions kotlinc cannot answer (for example `docs/NATIVE.md`), format
  references (`docs/METADATA_NOTES.md`), and user- or contributor-facing guides. Update one when a
  change alters what it states; never append a per-change log entry or a status section.

# Compiler implementation and review rules

These are repository invariants, not suggestions. Read this file before changing the parser,
resolver, checker, symbol providers, common lowering, or backends. Reviewers should reject a change
that violates one of them even when its focused regression test passes.

## Rust module structure

- Organize modules by one semantic responsibility or ownership boundary, not by chronology, file
  size alone, or arbitrary line ranges. Prefer names such as `signature_graph`, `body_check`, and
  `overload_selection`; do not create numbered shards such as `calls_1.rs` or `part_2.rs`.
- Use Rust's module system (`mod`, private items, and narrow `pub(super)`/`pub(crate)` APIs) for
  source organization. `include!` is reserved for generated code from `OUT_DIR`; it is not a
  substitute for modules and must not be used to make a monolith look split.
- Keep a module root (`foo.rs` or `foo/mod.rs`) as a small facade: declare child modules, re-export
  the intended surface, and contain only genuinely shared orchestration or types. Do not put the
  implementation back into the facade.
- Keep data types with the code that owns their invariants. Put cross-phase contracts in a small
  boundary module; put phase-specific algorithms in their owning modules. A dependency cycle is a
  signal to move the shared contract upward, not to widen visibility across unrelated modules.
- Default to private. Expose the smallest interface that an adjacent phase needs. Do not make
  fields or helper methods `pub(crate)` merely to enable a file split; define an explicit boundary
  type or operation instead.
- Prefer cohesive free functions and small responsibility-focused types over one type with an
  enormous inherent `impl`. Split a large implementation by extracting collaborators (for example,
  candidate collection, argument mapping, data-flow, or diagnostics), not by scattering arbitrary
  groups of inherent methods across files.
- Avoid generic `util`, `helpers`, `common`, and `misc` modules. Name the domain operation they own;
  if unrelated callers need it, identify the actual shared abstraction first.
- Production Rust files should normally remain below 2,000 lines. At 3,000 lines, split the module
  before adding another responsibility. No hand-written source or test file may reach 10,000 lines.
  Existing files above 3,000 lines are migration debt: do not increase them; reduce or extract a
  coherent responsibility in the same change when touching them substantially.
- Tests live beside the smallest owning module when they exercise private behavior. Put public,
  cross-module behavior in `tests/`; put reusable fixtures in a clearly named test-support module.
  Moving tests out of a production file is useful, but does not count as decomposing production
  responsibilities.
- For compiler work, module boundaries should follow the pipeline and lifetime boundaries:
  parsing, stable header inventory, signature constraints/solving, checked FIR body construction,
  common lowering, and target emission. Temporary migration adapters belong in explicitly named
  bridge modules and must shrink as the direct path lands.

Useful structure audit commands:

```text
find src tests crates -name '*.rs' -type f -print0 | xargs -0 wc -l | sort -nr
rg -n 'include!\(' src tests crates
find src tests crates -type f | rg '/[^/]+_[0-9]+\.rs$'
```

Generated files are exempt from the line guideline. Every other hit at the thresholds, every
non-generated `include!`, and every numbered shard requires an architectural fix or an explicit
review explanation tied to an active migration plan.

## Names and symbols

- Source spelling is lookup input, not symbol identity. The parser retains the spelling and source
  span of a reference. Resolution binds it once to a stable, qualified, interned symbol identity.
- After resolution, types, annotations, properties, classifiers, and selected callables travel as
  resolved identities. Later phases must not recover a symbol from its spelling.
- Resolve every annotation reference through the normal scope/import rules, including an
  unqualified source spelling, and store its qualified `TypeName` identity. Preserve the original
  spelling only for source rendering and diagnostics; semantic checks compare qualified identities,
  never annotation strings or simple names.
- A qualified expression is resolved left to right. The first segment is selected at scope-tower
  priority; a local/property root wins over a same-named package or classifier. Failure on a later
  segment never backtracks and reinterprets the root.
- Scope and `SymbolSource` expose the same candidate shape. Candidate collection may combine both;
  overload selection is a separate operation over that combined list.
- Do not add origin-specific resolution paths for local/module/classpath/Java/Kotlin declarations.
  Providers normalize declarations into the common semantic model at their boundary.
- Do not infer semantic facts from names. Arity, function/SAM shape, members, constructors,
  annotations, nullability, and inheritance come from declarations or metadata.
- Constructors are ordinary callable candidates with a constructor kind, not a parallel overload
  system. Primary and secondary constructors share candidate construction, argument mapping, and
  selection; declaration annotations contribute typed selection facts instead of spawning another
  candidate structure.

## Phase ownership

- The resolver/checker owns name binding, candidate construction, overload selection, argument
  mapping, and semantic types. An unresolved or ambiguous reference is a frontend error.
- Common lowering consumes checked identities and decisions. It must not call a resolver, search
  imports/scopes/classpaths, retry a lookup, reconstruct an overload, or silently fall back.
- Backends own representation: JVM owners/descriptors, boxing/storage, value-class representation,
  bridges, platform supertypes, and platform-specific emitted helpers. These facts must not affect
  source resolution unless Kotlin semantics explicitly expose them.
- Frozen dependency inventories are declaration evidence, not emitted uses. Select executable
  dependency roots from the bodies the target emits, not the whole callable or expression arena.
  Provider header facts must not invent checked source-call/export obligations or call-edge
  singleton variants; they still participate fully in declaration authentication and ambiguity.
  Dependency prewalks and actual lowering share the same common-operation decision. Retained
  external exports remain callable edges, even without a source selection in the current file.
  Raw accessor authentication proves the exact declaring class and property group, as well as
  the selected getter/setter slot. Matching a function signature alone does not prove membership.
  Positive primitive queries do not preempt function-invocation/builtin priority or replace the
  canonical producer-origin and selected-declaration ambiguity diagnostics.
- A fact every expression of a kind has, or one a copy of the expression must keep, belongs on
  the IR node or in its operation's payload, not in a new `IrFile` side table. A table that stays
  (a backend's own realization fact) is classified in `src/ir/expression_copy.rs`, which does not
  compile until every `IrFile` field is. See `docs/PHASE_FACTS.md`.
- Common FIR/IR lowering records debug-local source identity, semantic role, and inline-frame
  provenance. It must not format JVM/kotlinc synthetic local spellings such as `$iv`, `_u24`, or a
  `$lambda$N` implementation name; the JVM debug-info boundary owns those conventions.
- Common IR records parameter source identities and compiler-generated provenance. A backend may
  format those identities for its ABI (`$completion`, capture prefixes, synthetic/mandated flags),
  but must not reconstruct them from a descriptor, invent `pN` reflection names, or silently omit an
  enabled parameter-metadata attribute when the recorded identity and physical arity disagree.
- Kotlin metadata is authoritative for Kotlin declarations. Complete missing metadata decoding
  instead of adding stdlib/class-name/member-name exceptions. Java/classfile facts are used only for
  declarations that do not have Kotlin metadata.
- Inheritance traversal is core behavior over the common class model. Providers return direct
  declarations and direct supertypes; they must not independently return inherited duplicates.
- Capture candidates and proven selections have different lifetimes. A full receiver inventory is
  a temporary body-check overlay; only selected inputs enter the declaration-owned capture ledger.
  Memoized local methods do not repeat receiver-use accounting on inference revisits. Preserve their
  proven selections and refresh current types/bindings instead of treating zero new uses as non-use.
  Receiver declaration roles (source lambda span and slot, or declared extension/context span)
  own capture identity across rebuilt scopes. Transient scope addresses and receiver coordinates
  never correlate revisits; they describe only the current checked body's operand. Isolated class
  bodies reinstate the recorded role, never infer it from a label, type, or relative depth.
  Enclosing-instance revisits correlate by resolved classifier identity and remain outside the
  closure-id namespace.

```text
rg -n 'registered_local_method_is_complete|finalized_.*captures|uses_before|drop_unused_implicit_receivers' src/resolve.rs src/resolve
rg -n 'receiver_capture_ids|receiver_role|implicit_receiver_role|refreshed_local_receiver_capture' src/resolve.rs src/resolve
rg -n 'with_declarations|is_selected|requires_declaration|klib_body_callables|emitted_body_roots' src/compiler/dependency_body_emission* src/klib_lowering src/backend/dependency_facts.rs
```

## Interned-name rule

- `TypeName::render()` is a boundary conversion. Production uses are acceptable only when producing
  diagnostics/traces, serializing an external format, or handing a name to a backend/classfile API
  that genuinely requires text.
- Never render for lookup, equality, prefix/suffix/segment inspection, map keys, or round-tripping
  back through `type_name()`. Add/use a `TypeName` or name-tree operation instead.
- Likewise, do not intern arbitrary property/callable spellings merely to use a type-name API.

## No fallback rule

- Do not make an invalid intermediate state work by trying another scope, source, spelling, owner,
  or lowering path. Preserve the frontend error with a clean, self-explaining diagnostic.
- Compatibility branches are not harmless: if the common path replaces one, delete the branch and
  its helper. Do not retain it behind `#[allow(dead_code)]`.

## One rule, one path

- A Kotlin rule (applicability, candidate ranking, a common-supertype join, a type-variable
  binding) is implemented once. A fix to a rule goes through the shared path, or deletes the path it
  patches. Never land the same rule again for another call kind, receiver tower, or typer.
- `legacy-baseline.tsv` counts the duplicate typers, unifiers and joins, the `fn select_*`
  definitions, and the lines of the temporary signature bridge. The lint job and the pre-commit
  hook fail when a row grows (`just legacy-baseline-check`). After deleting legacy surface, lower
  the rows with `just legacy-baseline`; it never raises one. Raising a row is a hand edit that the
  pull request must justify.

## Snapshot publication

- A result derived from a filesystem or classpath snapshot must prove that snapshot is current
  before publishing any externally visible state. Publication includes replacing a stable cache
  file as well as sending a response; suppressing the response after a write is too late.

Useful audit command:

```text
rg -n 'snapshot_is_current|dump_cache::store|write_framed' crates/krusty-lsp/src
```

## Review-first smell scan

Review these before reading a diff linearly:

1. `render()` outside diagnostics, tracing, serialization, or backend emission.
2. Any `resolve_*`, import/classpath lookup, overload scan, or spelling-based dispatch in
   `ir_lower.rs` or a backend.
3. “try X, then Y”, origin checks, and local/module/classpath branches after candidate collection.
4. Hardcoded Kotlin library members or classifiers that metadata should provide.
5. Semantic decisions based on JVM descriptors, primitive wrappers, value-class storage, bridges,
   or platform supertypes.
6. Name-derived arity/function/SAM shape, string annotation comparison, and non-FQN annotation
   checks after resolution.
7. Duplicate constructor/call/property candidate structures or copied overload-selection loops.
8. Any `#[allow(...)]` surviving in touched code, new `#[allow(dead_code)]`, silent
   `Ty::Error` recovery, skipped diagnostics, or tests weakened to fit the implementation.
9. Diagnostic tests that use substring/prefix checks, search with `any`, sort output before
   comparison, or assert only rejection. Assert the complete emitted diagnostics and their count.
   Differential tests also assert exact file, line, column, message, and order.

Useful audit commands:

```text
rg -n '\.render\(\)' src
rg -n 'resolve_|get_class|classpath|fallback|or_else' src/ir_lower.rs
rg -n '#\[allow\(' src
git diff --name-only origin/master... | rg '\.rs$' | xargs -r rg -n '#\[allow\('
rg -n '\$iv|_u24' src/fir_lower
rg --pcre2 -n -U '(front_end_diagnostics|compiler_diagnostics|krusty_(stderr|stdout|errors)|\bdiags?\b|\bdiagnostics\b)[\s\S]{0,240}(contains|starts_with|ends_with|\.(any|all|sort|sort_by|sort_by_key)\()' tests
```

Every hit requires semantic review; the commands are smell detectors, not blind bans.

## Where reviewers look first

Follow data ownership rather than starting at the changed test:

1. Name identity and segment operations: `crates/krusty-core/src/`, `src/names.rs`.
2. Scope-tower lookup and normalized candidate collection: `src/resolve/scope.rs`,
   `src/symbol_source.rs`, `src/symbol_resolver.rs`, `src/module_symbols.rs`.
3. Candidate union, applicability, overload selection, diagnostics, and recorded decisions:
   `src/resolve/` and its small facade in `src/resolve.rs`, then `src/assignable.rs` for type
   compatibility. Follow the named responsibility module; do not assume the facade owns the logic.
4. Kotlin metadata normalization: `src/jvm/metadata.rs` and `src/jvm/classpath.rs`. Check that Kotlin
   metadata becomes common semantic structures at this boundary rather than leaking JVM queries into
   resolution.
5. Lowering and emission: inspect `src/ir_lower.rs` for accidental lookup or semantic decisions,
   then the relevant file in the backend crate (`crates/krusty-jvm/src/`, or the class-file layer
   under `src/jvm/`) only for physical representation.
6. Tests: require a repository-owned regression plus kotlinc comparison through the harness when
   behavior or diagnostics are in question. Do not accept a corpus pin as the only regression.

When a review finds the same architectural mistake twice, add the invariant and a targeted audit
command here. Do not bury recurring rules only in a review comment or session transcript.

## Lint suppressions

- A change that touches a function, type, or module carrying a `#[allow(...)]` must try to retire
  that suppression. Delete it, re-lint, and keep it only if the lint still fires — most of them are
  stale, and one left in place is the reason the next one gets added beside it.
- If the lint still fires, fix the finding rather than the suppression where the fix is ordinary:
  a `clone()` on a `Copy` type, an unneeded `return`, a redundant closure, a `map_or` that is an
  `is_some_and`. An argument count over the threshold is fixed by giving the arguments that travel
  together a named type, not by suppressing it.
- Never add a suppression to land a change. `#[allow(dead_code)]` on new code is already a review
  smell (scan item 8); the same applies to `clippy::too_many_arguments` on a new signature.
- Prefer deleting a suppression to converting it. `#[expect(...)]` reports an *unfulfilled
  expectation* when the lint does NOT fire, so under contributors' unpinned local toolchains it
  becomes a new baseline row on the next contributor's machine rather than a self-expiring
  suppression.

### `clippy-baseline.tsv`

The baseline is keyed by **file + message + count**, and `clippy-baseline-check` fails only on a
NEW file+message row or a HIGHER count. Removing findings is therefore always safe. A moved file is
not: relocating code creates rows under the new path, so an extraction must leave the new files
with no findings at all.

It is enforced by the lefthook **pre-commit hook** and CI's **lint job**. CI installs one exact Rust
release, named in its workflows; moving to a newer one is a change of its own that fixes, or states
what it knowingly accepts of, the new release's findings in the same pull request. It can still
drift in both directions as toolchains move, findings are fixed without unfreezing, or a stale green branch lands
after its baseline snapshot: a stale-low entry blocks every commit, and a stale-high one silently
licenses a real regression in that file.

Refreezing with `just clippy-baseline` after intentionally fixing or knowingly accepting findings
is the prescribed action, not a last resort. What it must not be is silent: a refreeze absorbs
every unrelated finding present at that moment. Fix what is mechanical, state in the commit message
what is knowingly accepted and why, and never refreeze merely to get a commit through — a hook
failure naming files your change never touched means the baseline has drifted and wants its own
change, not a quiet reset inside yours.

## Validation

- Work test-first and compare diagnostics/behavior with kotlinc through the repository harness.
- A portable Native regression must establish its expected result through the JVM/kotlinc oracle
  before asserting the Native result. Use `expect_box_ok_with_stdlib` (or the result-returning
  equivalent when the exact value matters) before `expect_native_box`.
- **Keep one shared portable regression inventory.** Store each whole portable Kotlin program
  once in `tests/box_regressions/`; select it through the canonical backend/version matrix.
  E2E artifact or strict backend guards reuse that source with `include_str!` and preserve all
  original inputs and assertions. A missing backend capability is not a platform-specific
  language or setup exception; report the gap without cropping or removing shared coverage.
  Genuinely platform-specific parts carry a `PLATFORM-SPECIFIC` explanation or move to their
  owning E2E leaf. This rule does not require an unrelated backend fix in a frontend change.
- Do not add failure/applicability allowances, skips or platform exclusions without explicit
  approval for the exact case; preserve existing whole controls. Audit fixture moves and
  matrix selection with `git diff <base>...HEAD -- tests .github/workflows/ci.yml`, and run
  `scripts/check-outcome-lists.sh <base> HEAD`.
- Use `./run-tests.sh`; do not use release builds for ordinary validation.
- `gate` is a Cargo profile: `--profile gate`. Never `--target-dir target/gate` or
  `CARGO_TARGET_DIR=target/gate`; that builds the dev profile into `target/gate/debug`, which
  nothing reuses and the harness now deletes.
- Do not weaken or replace an existing test to make a new path pass. Add distinct tests for
  semantically distinct source forms.
- Resolver work is complete only when the conformance survey has no resolver-related skips or
  regressions, including previously skipped cases.
- Keep one test process unless parallel execution is strictly necessary. Ordinary test processes
  use a 120-second deadline by default. The product e2e suite is one process under
  `KRUSTY_E2E_TIMEOUT_SECONDS` (60 minutes); do not split it into shards to stay under the ordinary
  ceiling. Deadlines must remain configurable for slow systems; timeout output must identify the
  active test/case well enough to diagnose loops.

See also `docs/ARCHITECTURE.md` and `docs/TEST_HARNESS.md`.
