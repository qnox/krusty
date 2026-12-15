# Building an intellij-community target with krusty

`krusty_jvm_library(use_worker = True)` speaks the same worker vocabulary as intellij-community's
`build/jvm-rules` `jvm-inc-builder`, so a `jvm_library` target can be moved onto krusty by changing
which rule it loads — not by rewriting its options.

Everything below was derived from that repository at `3f14adc599ef`, and the option table was
checked against the worker in this repository.

CI downloads the three affected files from the pinned revision, checks that the patch applies, and
asserts the eligibility guards and both action mnemonics after applying it. The worker protocol is
covered separately by `tests/bazel_cli_contract_e2e.rs`. `smoke/` remains the executable
integration recipe: it compiles a Kotlin target with `krusty_jvm_library` and produces
`bazel-bin/greet.jar` holding `smoke/Greeter.class`, `META-INF/smoke.kotlin_module`, and a manifest,
with `1 worker` in the build's process summary (the `KrustyCompile` mnemonic itself shows only under
`--subcommands`, `bazel aquery`, or on failure). Verified against Bazel 9 and 8.4.2. The smoke build
needs two machine paths filled in and is not a CI gate or proof that a target as large as an IntelliJ
module builds.

## What the project's options become

`build/compiler-options.bzl` defines the defaults every target inherits. `kotlinc-options.bzl` turns
them into worker flags, and krusty's `--persistent_worker` parses exactly those:

| `create_kotlinc_options` | worker flag | krusty |
| --- | --- | --- |
| `jvm_default = "no-compatibility"` | `--jvm_default no-compatibility` | default methods, no `$DefaultImpls`, `jvmClassFlags` 1 |
| `jvm_default = "enable"` | `--jvm_default enable` | default methods plus the full compatibility surface: `access$…$jd` bridges on the interface, a `$DefaultImpls` holder whose statics forward to those bridges (`@Deprecated`, byte-tested against kotlinc), and `invokespecial` forwarder overrides on implementing classes |
| `jvm_default = "disable"` | `--jvm_default disable` | fully abstract interface, bodies on `$DefaultImpls` as receiver-first statics |
| `x_no_param_assertions` | `--x_no_param_assertions` | no `Intrinsics.checkNotNullParameter` |
| `x_no_call_assertions` | `--x_no_call_assertions` | inert; krusty emits no call assertions |
| `x_lambdas = "indy"` | `--x_lambdas indy` | what krusty emits already |
| `x_sam_conversions = "indy"` | `--x_sam_conversions indy` | likewise |
| `jvm_target = "25"` | `--jvm_target 25` | `-jvm-target 25` (class file v69) |
| `api_version` / `language_version = "2.4"` | `--api_version` / `--language_version` | accepted current mode and reported as a no-op; other versions are refused |
| `progressive = True` | `--progressive` | honored as `-progressive`: turns on the selected release's progressive language features, all of which krusty models, as kotlinc does |
| `x_x_language = ["+…"]` | `--x_xlanguage +…` | supported language features are forwarded; the project's eager-accessibility check is reported as a no-op |
| `opt_in = [...]` | `--opt_in …` | reported as a no-op because krusty does not enforce opt-in requirements |

`no-compatibility` and `disable` are emitted at parity with kotlinc; `enable` compiles but is not,
per the row above. All three build, so no target is refused for its `jvm_default` value —
but an `enable` target's jar differs from what kotlinc would produce, and its interface metadata
still advertises a compatibility copy that is not in the jar, which a downstream kotlinc compilation
can link against. `tests/jvm_default_mode_e2e.rs` carries the differential for each mode.

A value krusty cannot emit fails the action rather than producing a different artifact than the
target asked for. Today that includes `x_lambdas` / `x_sam_conversions = "class"`, an
`api_version`/`language_version` other than 2.4, a `-XXLanguage` feature outside the modelled set,
`--warn` other than `off` or `report` (the compilers' default), `--x_explicit_api` other than `disable`, `--src-jars`, and any unknown
worker option.

## Wiring

Add a krusty release to `MODULE.bazel` as `README.md` describes; its compiler comes as a toolchain,
so no flag is needed. To run a compiler built from a checkout instead, override the module with
that checkout's `tools/krusty-bazel` and point the flag at the binary:

```python
bazel_dep(name = "krusty", version = "0.0.1")
local_path_override(module_name = "krusty", path = "/path/to/krusty/tools/krusty-bazel")
```

`//tools:krusty` below is a target the CONSUMING repository defines to wrap the binary built by
`cargo` (see `smoke/tools/krusty/` for a working one); it is not provided by krusty. Two
constraints that wrapper must respect, both found by running it: Bazel gives an action no
environment beyond what the rule passes — so a `set -u` script building its path from `$HOME` dies
with "HOME: unbound variable", and this is not sandbox-specific (`--spawn_strategy=local` behaves
the same); and under Bazel 9 `sh_binary` is no longer native and must be loaded from `rules_shell`.

```bash
cargo build --release          # in the krusty checkout
bazel build //some:target \
  --@krusty//:krusty_binary=//tools:krusty
```

Then, for a target you want krusty to build, swap the loaded symbol:

```python
# was: load("@rules_jvm//:jvm.bzl", "jvm_library")
load("@krusty//:defs.bzl", krusty_jvm_library = "krusty_jvm_library")

krusty_jvm_library(
    name = "util",
    srcs = glob(["src/**/*.kt"]),
    deps = [...],
    module_name = "intellij.platform.util",
    jvm_target = "25",
    # krusty resolves the stdlib by walking up from its own binary to `kotlin-versions` and looking
    # for `target/cache/kotlinc/<ver>` beneath it. (Its $HOME/.gradle and $HOME/.m2 fallbacks are
    # unreachable under Bazel, which passes no HOME. `KRUSTY_KOTLINC` in `env` is another way out.)
    # A binary shipped without one — a fresh worktree, a copied release artifact — fails with
    # "cannot locate kotlin-stdlib.jar; configure a Kotlin distribution or pass -no-stdlib".
    # `-no-stdlib` opts out and takes the stdlib from `deps` instead.
    kotlinc_opts = ["-no-stdlib", "-Xjvm-default=all", "-progressive"],
    use_worker = True,
    # JAVA_HOME comes from the execution platform's Java runtime toolchain. Anything else the
    # compiler needs (KRUSTY_KOTLINC, KRUSTY_TRACE) must be listed here: the rule passes `env` to
    # `ctx.actions.run`, which REPLACES the action environment — `--action_env` is not merged.
    # Measured, an action sees only what this dict carries plus TMPDIR; notably no HOME and no PATH.
    # That includes KRUSTY_BINARY if, like `smoke/tools/krusty/`, a wrapper reads it.
    env = {
        "KRUSTY_BINARY": "/path/to/krusty/target/release/krusty",
    },
)
```

## Which targets are eligible today

**Kotlin and mixed Kotlin/Java targets.** `jvm-inc-builder` compiles both languages in one action
(`--java-count` says how many of `--srcs` are Java), and the worker does the same in the same order:
krusty compiles the Kotlin with the `.java` files read as declarations, as kotlinc does, then the
action JDK's `javac` (`$JAVA_HOME/bin/javac`) compiles the Java against krusty's classes and the
classpath, and its classes go into the same jar. javac gets the options the builder derives
(`BuildContextImpl.buildJavaOptions`): `-g -deprecation -encoding UTF-8`, `--release <jvm_target>`
when javac's own release differs from the target and `-source`/`-target` otherwise, `-nowarn` under
`--warn off` unless a `--x_warning_level` entry raises a category back, `-proc:none` for
`--no-proc`, and `--add-exports` for each `--add-export`. A `--java-count` that disagrees with the
`.java` files in `--srcs` is a malformed request.

A Java-only target stays on the JPS builder in the integration patch: it is not a Kotlin compile.
A `module-info.java` is refused, because the builder then splits the classpath into a module path,
which the worker does not model.

**Targets using `associates`.** `--friends` grants a target visibility of another module's `internal`
declarations. krusty has no `-Xfriend-paths` and hides classpath `internal` members by design, so
such a target is refused rather than failing later with "unresolved" on every internal reference.

Note also that intellij's own `jvm-inc-builder` speaks length-prefixed PROTOBUF work requests, while
krusty's worker speaks line-delimited JSON (`requires-worker-protocol: json`). krusty is compatible
with the builder's ARGUMENT surface, not a drop-in replacement for the builder binary inside
intellij's own rule — which is why the target has to load `krusty_jvm_library` instead.

Three further gaps, each stated by the worker rather than discovered later:

* **No reduced ABI jar.** `--abi-out` gets a copy of the full jar, so a dependent rebuilds on any
  change instead of only on an ABI change. Correct, just less incremental.
* **Build-supplied compiler plugins are krusty's own.** `--plugin-classpath` reaches krusty as
  `-Xplugin`, so the plugin a jar declares runs as krusty's native implementation, and a jar krusty
  has none for is reported as an unsupported compiler plugin. The rules hand krusty only targets
  whose plugins are the serialization plugin; any other plugin stays on the JPS builder.
* **No source jars.** A target with `--src-jars` (generated sources) is refused.

`--resources` groups (`strip_prefix:add_prefix:file`) are copied into the output jar after the
classes. The entry name is the file path with `strip_prefix` removed and `add_prefix` prepended,
which is the name `jvm_library` puts in the module jar. A file outside the strip prefix fails the
action. The final entry must be a canonical relative jar path: absolute, drive-prefixed, empty,
`.`/`..`, repeated-separator, control-character, and non-UTF-8 names fail before the jar is changed.
A target with no `.kt` sources still writes the jar (manifest, then those resources), so an export
wrapper that only carries a module xml succeeds.

Options that are understood but change nothing krusty emits are reported in the work response, which
bazel prints, rather than dropped in silence.

One caveat on the rule itself: `krusty_jvm_library` has an attribute only for `jvm_target`, so every
other row above has to be re-spelled as a kotlinc flag in `kotlinc_opts`. That is not always
equivalent to the builder's own spelling — `--opt_in kotlin.RequiresOptIn` is inert, while the same
thing written as `kotlinc_opts = ["-opt-in", "kotlin.RequiresOptIn"]` FAILS the action, because the
CLI does not model `-opt-in` and the worker refuses anything it ignores.
## The macOS SDK repository (building on a Mac without JetBrains credentials)

intellij-community's C/C++ toolchain (the `llvm` Bazel module, exercised even by pure-JVM builds
because the toolchain registers globally) fetches an Apple Command Line Tools SDK package as the
`@@llvm++osx+macos_sdk` repository. On a machine where that download is not reachable (the fetch
goes through JetBrains infrastructure that answers 401 without credentials), any
`bazel build` in the repository fails during repository fetching — before a single krusty action
runs.

The workaround is a local repository override pointing at the SDK already installed with Xcode's
Command Line Tools. Create this layout anywhere (`/tmp/macos_sdk_override` here):

```
macos_sdk_override/
  REPO.bazel            # marker; a comment is enough
  BUILD.bazel           # empty
  sysroot/
    BUILD.bazel         # headers_directory target, see below
    usr/
      include -> /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/include
      lib     -> /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib
```

`sysroot/BUILD.bazel`:

```python
load("@llvm//:directory.bzl", "headers_directory")

headers_directory(
    name = "sysroot",
    path = ".",
    visibility = ["//visibility:public"],
)
```

Then add to every `bazel` invocation:

```
--override_repository=llvm++osx+macos_sdk=/tmp/macos_sdk_override
```

Two constraints, both found by running it:

* **Expose ONLY `usr/include` and `usr/lib`, as symlinks.** Symlinking the whole SDK breaks
  Bazel's globbing twice: `Ruby.framework` contains a self-referential symlink the glob walker
  follows forever, and man-page filenames containing `:` are invalid as Bazel labels.
* The `headers_directory` rule comes from the `llvm` module itself, so the override only works
  inside a repository that already depends on `llvm` (intellij-community does).

Setup on a new machine:

```bash
mkdir -p /tmp/macos_sdk_override/sysroot/usr
printf '# Local stand-in for the JetBrains-hosted macOS SDK package, which requires credentials.\n' \
  > /tmp/macos_sdk_override/REPO.bazel
touch /tmp/macos_sdk_override/BUILD.bazel
cat > /tmp/macos_sdk_override/sysroot/BUILD.bazel <<'EOF'
load("@llvm//:directory.bzl", "headers_directory")

headers_directory(
    name = "sysroot",
    path = ".",
    visibility = ["//visibility:public"],
)
EOF
ln -s /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/include /tmp/macos_sdk_override/sysroot/usr/include
ln -s /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/lib /tmp/macos_sdk_override/sysroot/usr/lib
```

With the override in place, a Kotlin-only target builds with the patch below:

```bash
KRUSTY_BINARY=/path/to/krusty/target/gate/krusty \
  scripts/intellij-krusty.sh //platform/icons-api:icons-api \
  --override_repository=llvm++osx+macos_sdk=/tmp/macos_sdk_override
```

## Compiling the project's own `jvm_library` targets

Rewriting every `BUILD.bazel` to load `krusty_jvm_library` does not scale. `tools/krusty-bazel/intellij/*.patch`
is applied to an intellij-community checkout and leaves `jvm_library` in place. With
`KRUSTY_BINARY` unset the patch is a stub and the JPS builder is unchanged. With it set to a built
`krusty` executable, a target is compiled by krusty when it has Kotlin sources (its Java sources,
if any, are compiled by javac inside the same action), no source jars, and no stubs-phase
compiler plugin. Its compile-phase plugins must all be the serialization plugin, which krusty runs
natively; any other plugin stays on the JPS builder.

The action sets `JAVA_HOME` from the build's tool Java runtime and, like `JvmCompile`, declares
none of the runtime's files: bazel lists tools among a work request's inputs, and the JPS builder
refuses a request with any input that is not the target's own. For the same reason the worker
starts with `--worker-input` naming the krusty executable, an input of every request, which a
handoff leaves out. It also starts the worker with
`--kotlinc-arg -no-stdlib`. The module classpath already contains `kotlin-stdlib`; the copied
binary cannot walk up to a Kotlin distribution of its own. It also passes
`-Xkotlin-reference-version` with the build's own Kotlin release (`_KOTLIN_VERSION` in
`build/jvm-rules/MODULE.bazel`), so krusty reproduces the kotlinc the JPS builder embeds. Both are
startup arguments, so each work request is exactly the JPS builder's.

A target krusty does not compile, for any reason, is handed to the JPS builder rather than failing
the build: the worker is started with the builder's command line (`--jps-builder`, one argument at
a time), runs it as a one-request persistent worker, and forwards the original request. The action
still succeeds when the source is valid, and its output records why:

```text
krusty: target '//platform/eel:eel' is left to the JPS builder: krusty reported errors
<krusty's report>
```

The reason keeps the failure's kind, so a krusty bug stays visible: `krusty failed with an internal
error` (a panic), `krusty does not implement everything the target uses` (a native plugin's
refusal), `krusty rejects the command line`, or `krusty reported errors`. The patches target
`954412bd36b1`, the last revision on a 2.4 Kotlin release (2.4.21-RC). `0000-kotlin-2.4.21.patch`
moves every Kotlin artifact the build downloads, and `_KOTLIN_VERSION` with them, to 2.4.21, the
release krusty supports, with that release's checksums. CI checks that the patches apply there in
order and leave no 2.4.21-RC artifact (`scripts/check-intellij-patch.sh`). Further checkout fixes (a module dependency the compiler cannot see, a
repository that fails to fetch) are additional patches in the same directory, applied in name
order by `scripts/intellij-krusty.sh`.

```bash
cargo build --profile gate -p krusty-cli --bin krusty
scripts/intellij-krusty.sh //platform/icons-api:icons-api
```
