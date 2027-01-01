# krusty plugin API — design PoC

Kotlin compiler extensions live in **two worlds** with very different coupling to compiler
internals. krusty must support each through a different door. This document describes the PoC in
`src/plugins/`.

## The two worlds

| World | Real Kotlin mechanism | Contract | Can mutate existing decls? | krusty door |
|---|---|---|---|---|
| **Deep compiler plugins** | FIR + IR backend extensions (Compose, kotlinx.serialization, Parcelize, all-open) | subclass concrete kotlinc IR, mutate a shared graph | yes | **native IR plugin** (`IrPlugin` trait) |
| **Codegen processors** | KSP, APT/kapt (Micronaut, Dagger, Room, Moshi) | implement stable interfaces, *read* symbols + *emit new files* | no (codegen only) | **codegen host** (`ksp` module) |

The dividing line is the API contract, not effort:

- FIR/IR extension points hand the plugin a **live, concrete `IrModuleFragment`/`FirSession`** it
  rewrites in place. You cannot shim that across a process boundary — to satisfy it you must *be*
  kotlinc. So krusty cannot host these JARs; it **reimplements** the few that matter as native
  passes over its own `IrFile`.
- KSP/APT are **interface-based and codegen-only**: input is a read-only symbol view, output is new
  source files; existing declarations are never touched. That contract *is* shim-able — a JVM
  sidecar with a shim JAR implementing `Resolver`/`KSClassDeclaration` (KSP) or `javax.lang.model`
  (APT), backed by IPC to krusty's resolver, runs the real processor JAR **unmodified**. One host
  unlocks the whole annotation-processing ecosystem.

## AST or IR? (the core placement decision)

**Neither raw AST alone nor late IR alone — split by phase, because raw AST has no resolved types.**
Kotlin never exposes the parse tree (PSI) to generation/transform plugins; every mechanism (FIR,
backend IR, KSP, APT) works on a *resolved* representation. A plugin must reason about a field's
type, a class's supertypes, whether a function is `@Composable` — none of that exists pre-resolution.

krusty's pipeline `stream headers → resolve stable signatures → check bounded bodies → checked FIR
→ common lowering → IR passes → emit`
gives two hooks that map to FIR's phase split:

| Plugin job | Hook | Level | Why this level |
|---|---|---|---|
| declaration + supertype generation (symbols user code references) | signature phase (pre-typecheck, global) | stable signature model | generated symbols must exist *before* typecheck so references resolve |
| body generation / expression rewrite | IR pass (post-common-lowering) | `IrFile` | needs resolved types and checked operations; feeds the backend directly |

The forcing constraint: a class introduced only at IR level (post-typecheck) cannot have been
type-checked against by user code in the same module. `value_classes` is IR-only **only because** it
rewrites existing declarations and introduces no referenced symbols. Real declaration generation
(serialization's `serializer()`, Compose synthetics) must inject at the **signature phase**.

The PoC `IrPlugin` trait names all three phases; in this self-contained PoC they all run over
`IrFile` for testability, but the doc comments mark `generate_declarations`/`generate_supertypes` as
**production-hosted at the signature phase**, and `transform_bodies` as the genuine IR pass. KSP/APT
straddle: read a resolved view, emit source that re-enters at the parser.

## World 1 — native IR plugins (`IrPlugin`)

A native plugin is a pass over `IrFile`, exactly like `jvm::value_classes::lower_value_classes`. It
runs after checked-FIR common lowering and before backend emit. The trait mirrors Kotlin's **three** real extension
points so a port maps method-for-method:

| `IrPlugin` method | Kotlin extension point | Job |
|---|---|---|
| `generate_supertypes` | `FirSupertypeGenerationExtension` | add interfaces/superclasses to existing classes |
| `generate_declarations` | `FirDeclarationGenerationExtension` | synthesize new classes / members |
| `transform_bodies` | `IrGenerationExtension` (backend IR) | fill in / rewrite method bodies |

`PluginHost` runs the phases **globally** (all plugins' supertypes, then all declarations, then all
bodies) — matching kotlinc's phase ordering, so a plugin can rely on another's supertypes being in
place before its declarations run.

### Core→plugin handoff: `IrExpr::PluginPlaceholder`

When a desugaring needs **lowering-time information** (resolved types, explicit type arguments) that a
post-lowering plugin can't re-derive, core lowering does the detection but stays **generic**: it emits
`IrExpr::PluginPlaceholder { plugin, kind, exprs, data }` — `exprs` are already-lowered operands,
`data` carries resolved names, and their meaning is private to the named plugin. The plugin rewrites
each placeholder's arena slot in its `transform_bodies` pass. Core thus carries no plugin-specific ABI
(e.g. kotlinx member descriptors live in the serialization plugin, not core lowering).

The reified `kotlinx.serialization` round-trip uses this: core detects `fmt.encodeToString(x)` /
`fmt.decodeFromString<C>(s)` structurally (a `StringFormat` receiver + an in-file `@Serializable`
class) and records the format type + class in a placeholder; the serialization plugin specializes it
into the 2-arg `StringFormat` member call (with a `checkcast` for decode). A placeholder that survives
to emit (its plugin didn't run) is **declined** by `jvm_can_emit` — never miscompiled.

Phase separation is a **convention, not a structural guarantee**: every hook gets `&mut IrFile`, so
nothing stops `generate_declarations` from rewriting a body. This mirrors kotlinc (FIR/IR extensions
also get broad access) and is deliberate — the phase ordering, not a capability sandbox, is the
contract. A future tightening could pass a phase-scoped facade instead of raw `&mut IrFile`.

`PluginContext` builds its annotation index (`ClassId → resolved TypeName identities`) from checked
common IR. `IrClass::applied_annotations` already carries the resolved identities and folded
arguments, so plugins do not inspect parser syntax or compare annotation strings.

### Declaration status — `all-open`

kotlinc's all-open plugin is a FIR status transformer, not a generator: it makes `open` the default
modality of the classes its annotations match and of the members they declare. Its native port is
configuration only. `IrPlugin::open_by_default_annotations` names the annotations (from
`annotation=<fqname>` and the `spring`/`micronaut`/`quarkus` presets), and the frontend
(`resolve::plugin_status`) matches them the way kotlinc's `AbstractSimpleClassPredicateMatchingService`
does: a class's own annotation, a meta-annotation at any depth, or a supertype that matches, over
source declarations and dependency classifiers alike. The transformed modality is applied where each
declaration header is published, so the checker, common lowering and the backends all read the same
`open` declaration and no later phase knows a plugin was involved.

### Generated constructor — `no-arg`

kotlinc's no-arg plugin generates a zero-argument constructor in FIR and builds its body in IR. The
native port splits the same way. `IrPlugin::no_arg_constructor_annotations` names the annotations
(from `annotation=<fqname>` and the `jpa` preset), matched by the same class predicate as all-open
(`resolve::plugin_class_predicate`). Where headers are published, `resolve::plugin_noarg` reports
kotlinc's checker errors on the class name (a matched inner class; a superclass with no constructor
callable without arguments that is not matched itself). For each class that gets the constructor
(a matched, non-inner, non-local, non-value class that declares no constructor JVM callers can
call without arguments) it publishes the superclass constructor the new one calls as `<init>()`
(`ResolvedModuleIndex::no_arg_constructor`): a declared source constructor by identity, so its
access (a sealed superclass's marker accessor) comes with it, or an unrestricted one. Common
lowering builds the constructor from that decision: it delegates to that constructor, runs no
initializer, and carries `@Deprecated(level = HIDDEN)` and `@java.lang.Deprecated`, so Kotlin cannot
select it while Java and frameworks can. `invokeInitializers=true` is not implemented and fails the
compile (`UnimplementedOption`).

### SAM conversion receiver — `sam-with-receiver`

kotlinc's sam-with-receiver plugin is a `FirSamConversionTransformerExtension`: when the interface
declaring a SAM conversion's abstract method carries one of its annotations directly, the
conversion's function type takes the method's first value parameter as the receiver. The native
port is configuration plus one frontend fact. `IrPlugin::sam_with_receiver_annotations` names the
annotations (`annotation=<fqname>`; kotlinc does not register a `preset` command-line option).
Signature collection stores them on
the symbol table and publishes them into the module index, and the current-module providers answer
`SymbolSource::sam_with_receiver_annotations` from there, so every federated source the resolver and
checker use carries them. `symbol_resolver::semantic_sam_signature` reads the declaring classifier's
own annotations and sets `SamSignature::has_receiver`; every consumer already shapes the converted
function type from that flag, so lambda typing, lowering and emission need no plugin knowledge.

### Reference plugin — `serialization`

`@Serializable class Foo(val a: Int, val b: String)` → the PoC synthesizes the structure kotlinc's
serialization plugin emits:

- a nested `Foo$serializer` **object** implementing `kotlinx/serialization/KSerializer<Foo>` with
  `getDescriptor`, `serialize`, `deserialize`, `childSerializers` (decl phase);
- a static `serializer()` accessor whose body reads the `Foo$serializer.INSTANCE` singleton (decl
  phase; kotlinc places it on `Foo.Companion`);
- `childSerializers` filled (body phase) with a **real array of one element serializer per property**
  — its length tracks the field list and each element names that field's serializer
  (`kotlin/Int` → `…builtins/IntSerializer`, a nested `@Serializable` type → its own `$serializer`);
- a `write$Self` helper whose **name is version-dependent** (see Versioning below).

`serialize`/`deserialize` bodies are placeholder `return`s in the PoC — in production they call the
**real published `kotlinx-serialization-core`** runtime (`Encoder`/`Decoder`/`SerialDescriptor`).
Only codegen is native. This is the template for porting any FIR/IR plugin.

#### Versioning — codegen follows the target runtime

The serialization plugin takes a target ABI version (`SerializationAbi`) + module name, exactly as
krusty itself is pinned to a kotlinc version. The synthesized member shape changed across releases —
e.g. the per-class write helper is unmangled `write$Self` on core `< 1.6` but module-mangled
`write$Self$<module>` on core `>= 1.6` (Kotlin `>= 1.8.20`). Generated code that doesn't match the
linked runtime is a **runtime linkage error**, so version-aware codegen is mandatory, not cosmetic.
The PoC demonstrates the branch on the write-helper name; a full port carries a codegen profile per
supported runtime version, validated by the differential harness against each.

### Partial reimplementation — `compose`

`src/plugins/compose` reimplements `androidx.compose.compiler.plugins.kotlin` construct by
construct, byte for byte with kotlinc's output. Its registration is `ExtensionKind::PartialNative`:
a compile runs the pass, and `record_source_facts` (the `IrPlugin` hook that runs at the backend
handoff, the only point where the source text is still at hand) rejects any composable construct the
pass does not cover with `krusty's Compose compiler plugin does not support <construct> yet; compile
this module with kotlinc`. Until the coverage is complete `krusty refusals` reports the plugin, so a
Gradle build never depends on that rejection. Options that change the generated code beyond what is
covered (live literals, decoys, strong skipping off, the non-default feature flags) are
`UnimplementedOption` errors, and so is a nonempty `metricsDestination` or `reportsDestination`,
since krusty writes neither report yet.

Covered so far: `Unit` top-level composable functions with a block body whose parameters are
primitives or `String`, made restartable and skippable with kotlinc's `$changed`/`$dirty`
parameter tracking, and their calls to each other in the same file, which pass on what the caller
knows of each argument. Constant default arguments are assigned inside the group from a `$default`
mask, as kotlinc does, instead of in a `$default` synthetic. A `@Composable () -> Unit` parameter
takes the composable calling convention: it is called with the composer and its own state bits,
compared by identity, and passed on, and kotlinc's applier inference over such parameters is
recorded as `@ComposableInferredTarget`, an annotation the plugin makes visible to Kotlin metadata
(`DeclarationAnnotations::push_metadata_visible`). A composable lambda passed to such a parameter
that captures nothing is memoized as kotlinc's `ComposerLambdaMemoization` does: a
`composableLambdaInstance(key, false, …)` property of the file's `ComposableSingletons$<file>Kt`
object, a class the plugin declares itself (`IrFile::mark_declarationless_class` gives it
kotlinc's synthetic-class `@Metadata`), read at the call; the lambda's body is a skippable group
of its own. One that captures value parameters of its function is remembered in the composition
by `rememberComposableLambda` instead, with its implementation left in the file class. That runtime
function is itself composable, so its `RuntimeFunction` declares the `$composer` and `$changed`
parameters the transform appends (`appended`), and the target checks them against the compiled
declaration's tail before it realizes the call. Durable group keys,
`sourceInformation` strings, trace markers and `@FunctionKeyMeta` (class file only, never Kotlin
metadata, as kotlinc's IR plugin adds it after FIR serialization) follow kotlinc's formulas. A function takes a `$changed` (and `$dirty`) int for every ten
parameters. A parameter whose type kotlinc infers stable is compared with `changed`, an unstable one
with `changedInstance`, and one decided only when the function runs by the caller's stability bit,
with a call passing the `$stable` of its class. Every
other mode is an explicit decline at its declaration or call: a function with a receiver, a default
argument that is not a constant, a vararg, or another
result, a composable function type that returns a value, takes context receivers, takes ten or more values or is `suspend`, any other use of a composable lambda parameter, recursion
through lambda parameters, an explicit applier target, a call argument the pass cannot classify as constant, passed on or computed, a grouping annotation (`@NonRestartableComposable`, `@NonSkippableComposable`,
`@ReadOnlyComposable`, `@ExplicitGroupsComposable`), a call to a composable of another file of
the module, a call to a library composable that takes a receiver, declares default arguments, a
function-typed parameter that is not a composable function type, returns a result or is `inline`, a composable
lambda that captures a composable lambda parameter or passes a captured local to a composable call, holds
another lambda or is empty, a composable
whose lambda numbering another lambda or overload shares, and a class whose stability its file
does not decide. Every other public or internal class gets kotlinc's `$stable` field and
`@StabilityInferred`, whose initializer reads the `$stable` of fields' classes from other files
and Compose libraries, and whose `parameters` mask names the type parameters a generic class's
stability depends on; the inference reads the classifiers of fields and supertypes that the file
does not declare through `PluginRuntime::classifier`, which the handoff answers from the module's
and the dependencies' classifier facts.

The runtime functions the generated code calls (`Composer.startRestartGroup`,
`ScopeUpdateScope.updateScope`, `sourceInformation`, `traceEventStart`, …) cross the handoff as
authenticated identities. `record_source_facts` names each by its declaring package or classifier
and Kotlin signature through `plugins::runtime_declarations::PluginRuntime`. The compilation's
symbol source must select exactly one declaration, or the module is rejected. A plugin also asks
whether the compilation declares a classifier, which is how Compose detects the runtime version
(parameter names in source information). The selected
identities are frozen with the file's other dependency declarations. The JVM backend realizes the
calls after the plugin pass, as it realizes the file's own dependency calls. The recompose lambda
is placed as the one lambda lifted out of its function, so the JVM lifted-name pass names it
`<name>$lambda$0`.

### Partial reimplementation — `parcelize`

`src/plugins/parcelize` reimplements `org.jetbrains.kotlin.parcelize` the same way, byte for byte
with kotlinc's output, and is registered as `ExtensionKind::PartialNative` too. Its frontend hook
declares `describeContents()` and `writeToParcel(Parcel, Int)` on every `@Parcelize` class (or one
of the `additionalAnnotation` options) that does not declare them, as overrides of `Parcelable`'s
members; `FrontendCallable::is_override` carries that edge, and a plugin-declared member keeps a
`Unit` result instead of storing `kotlin.Unit`. `record_source_facts` records each parcelized
class's primary-constructor properties with their serializers, binds the `Parcel` and
`Parcelable.Creator` members the generated code calls through `PluginRuntime`, and gives the two
declared members placeholder bodies. The backend pass then writes the bodies, the static `CREATOR`
and its local class `Creator`, which implements `Parcelable.Creator<C>` with bridges to its erased
members. `Creator` has no declaration behind it, so it is marked declarationless with a local
visibility (`IrDeclarationlessVisibility::Local`), which its synthetic-class `@Metadata` records;
its bridges name their parameters after the plugin's own declaration of `Parcelable.Creator`
(`source`, `size`), as kotlinc's `AndroidSymbols` does, not after the platform class file.

Covered so far: final, non-generic, non-inner classes without a superclass or companion that
implement `Parcelable` directly and whose primary-constructor properties are `String`, `Byte`,
`Int`, `Long`, `Float` or `Double`, nullable or not (a nullable primitive is written behind a
presence flag, as kotlinc's `IrNullAwareParcelSerializer` does). Everything else is rejected at the
class with `krusty's Parcelize compiler plugin does not support <construct> yet; compile this
module with kotlinc`: objects, enums and value classes, open, abstract and sealed classes,
superclasses, companions (custom `Parceler`s), properties declared in the class body, other
property types, and the runtime's other annotations (`@IgnoredOnParcel`, `@TypeParceler`,
`@WriteWith`, `@RawValue`). `experimentalCodeGeneration=true` is an `UnimplementedOption` error.

## World 2 — codegen host (`ksp`)

The host models the **codegen-only fixpoint** that KSP and APT both follow:

```
resolve → run processors over symbol view → collect generated files
        → re-resolve (generated files add symbols) → repeat until a round produces nothing new
```

PoC pieces (Rust stand-ins for the JVM shim boundary):

- `Resolver` — the read-only symbol view a processor sees (`get_symbols_with_annotation`,
  `get_all_classes`). In production this is the **shim JAR's `Resolver` impl**, each method an IPC
  call into krusty's resolver.
- `SymbolProcessor` — stands for the JVM processor JAR across the shim (`SymbolProcessorProvider`
  → `process(resolver)`).
- `CodeGenerator` — captures `createNewFile` output. **Codegen only**: it appends files, never
  touches input IR — the host asserts the input is unchanged.
- `KspHost` — drives rounds to a fixpoint with a max-round backstop.

The sample chain proves multi-round feedback: `@GenerateBuilder` → a `*Builder` annotated
`@GenerateValidator` → a `*Validator`; round 3 finds nothing new → terminate. This is the shape of
Dagger/Micronaut codegen where one generated type triggers another processor. A `with_max_rounds`
backstop caps a non-converging chain deterministically (committing each round's work, then stopping).

### Versioning — KSP is tied to the kotlinc version

KSP ships **per Kotlin compiler version**: artifacts are coordinated `<kotlin>-<ksp>` (e.g.
`2.0.21-1.0.28`), and KSP's behavior depends on the compiler it embeds. So the sidecar toolchain is
*determined by* the kotlinc version krusty targets — not chosen independently. The build resolves the
pair from its dependency manifest and pins the host (`KspHost::for_toolchain`); krusty bakes **no**
kotlin→ksp table (same no-hardcoded-lists rule as the rest of the compiler). The host only guarantees
the spawned sidecar uses exactly that pair, and `KspToolchain::is_consistent` catches a manifest where
the KSP coordinate isn't prefixed by its Kotlin version before a mismatched sidecar emits wrong symbols.

### Interaction model — how the host drives real JVM processors

krusty is Rust; a real processor is JVM bytecode needing a live JVM + the KSP API. A JVM **sidecar**
is mandatory; the question is how thick the bridge. Two strategies:

- **A. Orchestrator** — the sidecar runs **real KSP + the Kotlin Analysis API over the same source**
  krusty compiles; krusty only spawns it, points it at the source + classpath, and ingests the
  generated sources (re-parse → fixpoint). **Zero type-system reimplementation, full fidelity.** Cost:
  the JVM re-parses source once (for KSP only, not codegen).
- **B. Native shim** — a shim JAR implements KSP's `Resolver`/`KSClassDeclaration`/`KSType` backed by
  krusty's serialized symbol model (this is the boundary the PoC models). No re-parse, but krusty must
  reimplement enough Kotlin **type-system** ops (`isAssignableFrom`, variance, type args) to satisfy
  processors — the exact divergence-from-kotlinc risk krusty fights elsewhere, and it needs the full
  generic type model first.

**Decision is driven by the build mode:**

| | CI (one-shot, cold) | Dev loop (repeated) |
|---|---|---|
| warm daemon / incremental cache | useless (process dies, cold checkout) | big win |
| orchestrator double-parse | paid once → fine | per-build cost |
| recommendation | **A (orchestrator)** | A, or B if double-parse latency hurts |

CI is the primary target → ship **A**. Cold-run cost is `JVM_start + max(krusty_compile, KSP_run) +
recompile_generated`; attack it with: a shipped **CDS/AOT archive** of the fixed KSP+analysis stack
(dominant cold cost; GraalVM native-image is out — processor JARs load at runtime via ServiceLoader +
reflection), **overlapping** KSP with krusty's own compile, an **annotation-presence gate** (never
spawn the JVM when no registered processor's trigger annotation appears), and **native frameworks
bypassing the JVM entirely** (serialization/Compose are native passes — only true APs spin a sidecar).
Drop daemon/incremental/zero-copy machinery for CI; it's dev-loop tooling.

## Hosting kotlinc plugin jars — the API surface

"World 1" says a FIR/IR plugin jar cannot run without being kotlinc. That holds for the compiler's
*services*, not for its API. Measured over twelve plugin jars (the first-party ones plus Poko and
Metro), about 97% of what plugins link against is data types, builders and helper functions; the
part that needs a running compiler is the session, symbol lookup, the IR plugin context and the
builtins. `tools/kotlin-plugin-api` turns that into a jar:

- `SurfaceGenerator` derives the surface from the plugin jars themselves: every compiler type they
  name, with the compiler's exact binary shape, and only the members they use or can override.
  Self-contained compiler classes (names, ids, predicates, cone types) and self-contained members
  (constructors, accessors, companions) keep the compiler's code; every other concrete member throws
  naming itself.
- Every reference plugin loads, links and passes bytecode verification against that jar and the
  standard library alone, which the project's tests check per plugin.

The surface is the boundary a host implements. The kotlinc API is unstable, so the surface is
regenerated per Kotlin release, never maintained by hand. Running a plugin needs an implementation of
the contract members it reaches: the services backed by krusty's resolved model, and the tree and
builder types it constructs. The registry keeps reporting such jars as `Unsupported` until a host
serves their extension points.

### Provisioning the host

A hosted plugin runs on the real compiler, so its host needs a JDK and kotlinc's jars. Neither is
needed by a build that uses no plugin jar, so `crates/krusty-plugin-host` fetches them only on
demand, in this order:

- **JDK:** `JAVA_HOME`, then the JDK behind `java` on `PATH` (judged by its `release` file, without
  starting it), then krusty's cache, then a pinned Eclipse Temurin 21 archive for the platform.
- **Compiler classpath:** `kotlin-compiler-embeddable` and its runtime closure, pinned per exact
  Kotlin version in `pins/kotlin-compiler.tsv`. Each jar comes from krusty's cache, else a copy from
  the Gradle module cache or `~/.m2` that matches the pin, else Maven Central
  (`KRUSTY_MAVEN_REPOSITORY` names a mirror).

Every download is printed as `info:` with what it is, its size, its URL and the plugin that needs
it; a build that finds everything in place prints nothing. A Kotlin version with no pinned classpath
is refused by its exact name, never matched to a neighbouring release. `KRUSTY_OFFLINE=1` turns
downloads off and fails with everything that is missing.

### Starting the host

`Host::start` runs `java` on the provisioned classpath with krusty's adapter in front of it. The
adapter is Kotlin source (`crates/krusty-plugin-host/adapter/`) that the provisioned
`kotlin-compiler-embeddable` compiles once into the cache, so it always links against the exact
compiler it runs on; the first build prints that it is compiling it. The cache key is the source and
the pinned identity of the compiler classpath, so a corrected pin builds afresh, and a cached jar is
run only while it has the digest recorded when it was built. The host greets krusty with the
compiler's `KotlinCompilerVersion`, and a host whose compiler is not the build's exact Kotlin version
is refused.

krusty drives the host over its stdin and stdout in length-prefixed frames
(`src/protocol.rs`, versioned by `PROTOCOL`). It runs on the provisioned JDK with `JAVA_HOME` set to
that JDK, so a plugin that looks for one finds the JDK it runs on. Plugins may print, so the host
moves `System.out` to stderr, which is the user's. `Host::load` loads a plugin classpath as
`-Xplugin` does, except that it refuses an entry that is neither a directory nor a jar, and a legacy
`ComponentRegistrar`, instead of loading them as no plugin. Its command-line processors read the
`-P` values through kotlinc's own option parser, so an unknown or missing option fails with kotlinc's message. The registrars then register into one extension storage
of a configuration made by kotlinc's own `CompilerConfiguration.create()`, so each sees what those
before it registered, and the host reports every registrar with what it added. The resources they
register live as long as the loaded set: `Host::unload`, a later load, a failed load and stopping
the host all dispose them through kotlinc's `Disposer` and close the class loader. The plugins are not run yet:
until the IR round trip lands, the registry still refuses a non-native plugin jar as `Unsupported`.

### The compilation's session

An IR plugin looks declarations up through `IrPluginContext` and builds IR against kotlinc's
builtins, so the host needs kotlinc's own view of the build's dependencies. `Host::open_session`
gives it one: the host runs kotlinc's JVM configuration, frontend and fir2ir phases over the
`SessionRequest` (the build's exact classpath, standard library included, its JDK, module name,
language and API versions and JVM target) with no source files, kotlinc's own `allowNoSourceFiles`
mode, and keeps the `Fir2IrActualizedResult` whose plugin context IR plugins receive. kotlinc's
errors refuse the session in kotlinc's words, such as
`error: JDK home directory does not exist: <path>`; its warnings go to stderr. The module's sources
are not part of the session: krusty supplies their IR.

`Host::resolve` finds declarations in the session by `CallableIdentity`: the owner, the name, and
the signature as kotlinc's IR declares it (type parameter count, context parameters, extension
receiver and value parameter types, a vararg parameter by its array type, each type with its
nullability and the classes of its annotations). A type parameter is named by the declaration that
owns it: the callable itself, or a class by its full name, so an inner class's member names its outer
class's `T` as `Outer`'s and never as the inner class's own. The lookup goes through the same plugin context a
plugin uses, and an identity that names no declaration, or more than one, fails by name. This is the
identity krusty names a dependency's declaration by when it hands the host IR that calls it.

### The module's IR

`Host::generate` hands the session the module's own declarations as a `ModuleIr` (`krusty_plugin_api::ir`, plain data in the plugin API, so the compiler builds it without depending on the host): each source file
with its path, package and text, and its functions in kotlinc's IR shape, every element with the
UTF-16 offsets kotlinc gives the same source. The host builds them as fir2ir builds a module's
sources (every declaration first, so a body can call any function of the module, then every body),
adds the files to the session's module and runs the loaded plugins' IR generation extensions over
it, in registration order, with the session's plugin context. A call names a module function by its
file and position, and a dependency's function by its `CallableIdentity`. IR the host cannot build
yet, such as a type annotation or a module function's type parameters, refuses the request by what
it is, before anything is added; a session builds one module.

`Host::generate` returns the module the plugins left, as a `ModuleIr` again (`adapter/ModuleOutput.kt`
frames it): the files krusty sent, each with every declaration it holds now. An element a plugin made
without a source position keeps kotlinc's `UNDEFINED_OFFSET` or `SYNTHETIC_OFFSET`, which `Span`
spells as `Span::UNDEFINED` and `Span::SYNTHETIC`. The whole module is written before it is sent, so
IR the plugin IR does not cover, such as a `when` a plugin made, refuses the module by what it is,
naming the element, instead of returning the module without it. A test runs a plugin that changes
constants and adds calls, and requires the exact module it leaves.

The IR covers top-level functions with regular parameters and a block body (an expression body as
the block kotlinc makes of it), local `val` and `var`, constants, reads and plain assignments of
parameters and locals, `return`, and calls to module and dependency functions with their type and
value arguments. A `const val` has its evaluated value as the initializer and a field of the
property's visibility, and a read of a constant is the value. An
abstract property is its accessors without bodies, and an accessor called through a class that
inherits the property names that class's fake override. A
`when` is the branches kotlinc makes of it, its subject in a variable. `is`, `!is`, `as`, `as?`
and the casts smart casts insert are type operators. `in` and `!in` over a `contains` are the calls
kotlinc makes of them; `..` and `..<` over a built-in range are the `rangeTo` and `rangeUntil` calls. A test compiles the same source with kotlinc and an IR plugin that dumps the module
with its offsets, then builds krusty's IR for it in the host under the same plugin, and requires the
two dumps to be identical.

krusty builds that `ModuleIr` from checked FIR: `plugin_ir::plugin_module_ir` analyzes the
module and runs Pass 2 with a `CheckedBodyObserver` that sees each checked body before common
lowering consumes it. Declarations come from the parser's unit and the resolved index, statements
and expressions from checked FIR, offsets from source spans converted to UTF-16. kotlinc's own
conventions are kept where they differ from the syntax: a call through a receiver starts at the
callee's name, and a member call names the member as the receiver's class sees it, a fake override
where that class inherits it (`hashCode` through a `String` is `kotlin.String.hashCode`). A nullability
widening is not an element of kotlinc's IR; every other conversion, and any construct the plugin IR
does not cover yet, refuses the module with the diagnostic "compiler plugins cannot run on this code
yet: krusty's plugin IR does not cover …", naming what it met. A second test builds a source of
private and internal functions, every constant kind, member and extension calls on a `String`, a
generic dependency call, and non-ASCII names in krusty and in kotlinc, and requires identical dumps.

The adapter builds against every supported compiler. Where kotlinc's IR API changed between
releases (`IrFileImpl` takes its module as a constructor argument from 2.4.20), the version-specific
source lives under `adapter/compat/<first release>/`, and `adapter.rs` lists the exact releases each
set builds for; a Kotlin version no set lists has no adapter.

### The session's declarations

An Analysis API host reads the session as an `AnalysisSession` (`krusty_plugin_api::analysis`, plain
data like the module's IR): every source file of the session in compilation order, each with its
path and its named declarations in source order. A declaration carries its kind (classifier kinds,
enum entry, function, property, type alias), its simple name, the range of its name, the range of
the whole declaration, and the index of the declaration it is declared in, which always precedes it.
Local and anonymous declarations are not part of a file's structure.

Offsets are kotlinc's, as in the module's IR: UTF-16 code units into the text kotlinc reads, where
`\r\n` and a lone `\r` are each one `\n`. A host maps a `PsiElement` offset to a declaration with
`AnalysisFile::declaration_at`, the innermost declaration whose range contains it, and converts
nothing. krusty builds the session from its parsed files' declaration outline
(`analysis_round::analysis_round`), the same outline that serves the language server and the KSP
round, so positions are never recovered by re-reading the source.

## Drop-in extension management — two layers, like kotlinc

Extensions have **two registration layers**, mirroring kotlinc exactly:

1. **Extension registration (general)** — `plugins::registry::PluginRegistry`. Records which compiler
   plugins krusty knows about, independent of any compilation — the analogue of a plugin's
   `CompilerPluginRegistrar` declaring its extensions to the compiler. Each known plugin maps a
   kotlinc plugin id to either a **native** reimplementation (`IrPlugin`, run in-process) or a
   **codegen host** (KSP, run via sidecar). `with_builtins()` ships serialization (native) + KSP
   (host); `register()` is open, so a third party can add a native extension (proven by test).
2. **Per-compilation activation** — `plugins::cli::PluginConfig`. The **exact switches kotlinc uses**,
   so an existing Gradle/Maven build works unchanged:

   ```
   -Xplugin=/…/kotlinx-serialization-compiler-plugin.jar
   -Xplugin=/…/symbol-processing.jar
   -P plugin:com.google.devtools.ksp.symbol-processing:apclasspath=/…/processor.jar
   -P plugin:com.google.devtools.ksp.symbol-processing:kspOutputDir=build/generated/ksp
   ```

`PluginRegistry::resolve(Activation)` **joins them** — registry × this unit's switches → the plugins
to run. Drop-in rules it enforces:

- **A jar is identified by what it declares, never by its name.** kotlinc finds a plugin through the
  registrar class listed in the jar's `META-INF/services/org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar`
  (or the legacy `…ComponentRegistrar`, which KSP1 uses); each `RegisteredExtension` records that
  class, and `registry::declared_registrars` reads it from the jar or directory. A jar named like the
  serialization plugin but declaring another registrar is that other plugin. A readable jar declaring
  no registrar holds no plugin — kotlinc loads nothing from it and compiles as without it — so it is
  accepted; an entry that cannot be read cannot be identified and is `Unsupported`.
- **Activation = a jar on `-Xplugin`** (or `-P` under the plugin id), never a krusty flag. Nothing
  runs by default: kotlinc without the serialization plugin synthesizes no serializer, so krusty's
  serialization pass runs only when the plugin is requested.
- **kotlinc's syntax exactly.** `-Xplugin=<jar>,<jar>` is repeatable and split on `,` (a `:` is part
  of the path); `-P plugin:<id>:<key>=<value>` and `-P=…`; the experimental
  `-Xcompiler-plugin=<jars>[=<key>=<value>,…]`, which kotlinc refuses to mix with the legacy pair. A
  modern registration's options configure the plugin its jars load, exactly as `-P` options under
  that plugin's id do (`PluginConfig::options_for`); an undeclared key there is kotlinc's
  `unsupported plugin option: <NO_ID>:<key>=<value>`. A missing jar and a malformed `-P` are
  kotlinc's own errors, in its words.
- **Versions are not flags.** Serialization's ABI comes from the `kotlinx-serialization-core` jar on
  `-classpath` (`SerializationAbi::from_classpath`); KSP's from its jar coordinate (`KspToolchain`,
  tied to the targeted kotlinc version). Same inputs as kotlinc → same codegen.

### Reliable diagnostics (drop-in safety)

`resolve` returns `diagnostics: Vec<PluginDiagnostic>` the driver forwards to the `DiagSink`. Because
silently dropping a plugin would emit wrong bytecode, each activated plugin gets an explicit verdict:

| Situation | Diagnostic | Severity |
|---|---|---|
| native reimpl (serialization, all-open, no-arg, sam-with-receiver) | `NativeSubstitution` — krusty runs its own ABI-matched impl; the supplied jar is **not** executed | INFO |
| hosted (KSP) | `Hosted` — the real jar runs via the sidecar | INFO |
| hosted (KSP), from a driver with no codegen host (`Activation::codegen_host == false`) | `HostUnavailable` — reporting it hosted would drop its generated sources | **ERROR** (fails the compile) |
| partly covered native reimpl (Compose) | `PartialSubstitution` — krusty runs its own pass, which rejects every construct it does not cover yet with an error at that construct and exit status 3; the Gradle integration tries krusty and hands only that refused module to kotlinc | INFO |
| `-Xplugin` jar declaring a registrar no extension answers to (any third-party FIR/IR plugin) | `Unsupported` — krusty can neither run nor substitute it | **ERROR** (fails the compile) |
| `-Xplugin` entry krusty cannot read (not a zip, not a directory) | `Unsupported` — it cannot be identified, so it cannot be honoured | **ERROR** (fails the compile) |
| `-P plugin:<id>:…` for an id no extension answers to | `Unsupported` (`plugin id '<id>'`) — the option cannot be honoured | **ERROR** (fails the compile) |
| `-P plugin:<id>:<key>=…` with a key the extension's command-line processor does not declare (checked where the extension lists its keys, as all-open does) | `UnsupportedOption` — kotlinc's own `unsupported plugin option: <id>:<key>=<value>` | **ERROR** (fails the compile) |
| `-P plugin:<id>:<key>=<value>` with a declared setting krusty's native pass does not implement (no-arg's `invokeInitializers=true`) | `UnimplementedOption` — the setting would change the generated code | **ERROR** (fails the compile) |

So a build that pulls in an unknown plugin fails loudly with a clear message ("remove the plugin or
compile this module with kotlinc") instead of producing a silently-broken artifact, a Compose module
either compiles exactly as kotlinc compiles it or fails at the first construct krusty's pass does not
cover, and a serialization build is
told plainly that krusty substituted its own implementation for the original plugin.

### Where the selection is made and carried

`resolve` returns the active native extensions as one `NativePlugins` value. The analysis carries it
(`frontend::PlatformProvider::with_native_plugins`) into signature collection (generated
declarations), body checking (expression plans such as `serializer<T>()`, and class rules such as
serialization's `@Transient` initializer check, `IrPlugin::check_frontend_class`) and, through
`CheckedIrFile::native_plugins`, the backend's plugin pass; each phase builds its `PluginHost` from
that one value, so they cannot disagree. Callers choose it explicitly:

| Caller | Selection |
|---|---|
| `krusty` CLI (`crates/krusty-cli`) | `resolve` over the command line's `-Xplugin`/`-P`/`-Xcompiler-plugin`; prints `info:` for a substitution, fails with `error:` otherwise. It starts no codegen host, so KSP is `HostUnavailable`. |
| Bazel persistent worker | the same CLI path; the worker refuses Bazel's plugin flags, so no plugin runs |
| `krusty-build` | invokes the CLI and refuses `-Xplugin`, so no plugin runs |
| language server | `PluginRegistry::every_native_extension()` — its project model reports no plugin classpath, and editor resolution of `Foo.serializer()` matters more than kotlinc's no-plugin behaviour |
| in-process test helpers (`tests/common::with_native_plugins`) | every native extension, as a serialization build selects |
| any other embedder | nothing unless it calls `with_native_plugins` |

## Reusing kotlinc's own plugin tests for conformance

krusty's correctness is defined differentially vs real `kotlinc`, and that extends to
plugins — **reuse the upstream suites rather than writing fresh ones** (both are Apache-2.0):

- **kotlinx.serialization** — the compiler plugin ships a box-test corpus at
  `plugins/kotlinx-serialization/testData/boxIr/*.kt` in the Kotlin source tree (present locally under
  `external-projects/kotlin-2.4.0/…`). These are `fun box(): String` round-trip tests in **exactly the
  format krusty's existing box harness (`tests/kotlin_box_ir_jvm_conformance.rs`, `just box-corpus`)
  already runs**. Point the harness at that directory, link the real `kotlinx-serialization-core/-json`
  runtime (the jars are in the local gradle cache), and a passing `box()=="OK"` is end-to-end proof the
  synthesized `$serializer` is correct. NOTE: requires the real `serialize`/`deserialize` bodies (the
  PoC stubs them), so this is the conformance *path*, lit up once bodies land — not green today.
  Available now with the same harness: a **bytecode/ABI diff** of krusty's `$serializer` vs kotlinc's.
- **KSP** — KSP's `test-utils` golden-symbol tests feed source to a test processor and assert on the
  resolved symbol model it observes. Under the **orchestrator** strategy they pass by construction
  (real KSP runs). Under the **native shim**, they are precisely the conformance suite for krusty's
  `Resolver` fidelity (does `getSymbolsWithAnnotation` / type resolution match kotlinc?). Downstream
  framework suites (Dagger, Room) run on the host as black-box e2e.

The same `box()` corpus the rest of krusty is gated on absorbs serialization for free — no new harness.

## The AST/signature layer is dual-use: KSP *and* a future LSP

A KSP host and an LSP server want the **same substrate**: a queryable resolved-symbol view over the
AST, carrying source spans. That is exactly KSP's `Resolver` shape. IR is the wrong layer for both —
it drops spans, assumes well-formed input, and is rebuilt per compile:

| Need | AST + resolve | IR (`IrFile`) |
|---|---|---|
| source spans (go-to-def, hover) | yes (`FunDecl.span`) | dropped |
| error-tolerant / partial code | yes | no (assumes well-formed) |
| resolved types / symbols | yes (`SymbolTable` + `TypeInfo`) | yes |
| incremental per-file | yes (krusty already streams per-file) | rebuilt per compile |
| body / codegen rewrite | no | yes |

So one front-half layer — call it `SemanticModel` (AST + resolved `SymbolTable`/`TypeInfo` + spans) —
serves **three** consumers:

- **KSP/APT host** — `Resolver` is a read adapter over it.
- **LSP** — completion / hover / go-to-def are read queries over it.
- **signature-phase decl-gen plugins** — contribute synthetic decls into it, then re-resolve.

Only **body transforms** (Compose, serialize/deserialize) need IR, and an LSP never runs the
backend — so the IR hook stays backend-only and LSP-irrelevant. This is the second, independent
reason declaration generation belongs at the AST/signature level, not IR. The PoC's KSP `Resolver`
is deliberately a read-only, span-carrying semantic view so this reuse is concrete rather than
aspirational.

## Why this split is the whole strategy

- **APT host first** — lowest coupling, reuses real `javac`; proves the front-stage fixpoint.
- **KSP host next** — biggest leverage; one host unlocks Micronaut, Dagger, Room, Moshi. Blocker:
  `Resolver` exposes generics everywhere, so krusty's `Ty`/`IrType` generic model must be complete.
- **Native passes** only for deep plugins with no codegen-only API (serialization, then maybe
  Compose — the largest single effort, version-locked to the Compose runtime ABI).

Every plugin is validated the krusty way: differential harness vs real `kotlinc` + the real plugin,
diffing ABI signatures / bytecode.

## Implementation status (rounds 1–6) and honest gap to the conformance bar

The dated entries below are an implementation history. References there to `ir_lower`, `TypeInfo`,
or parser-keyed symbol tables describe the code at the date of the entry; the current ownership
boundaries are the ones documented above and in `ARCHITECTURE.md`.

Landed on `master`, each round reviewed (cavecrew-reviewer), TDD:

| Capability | State | Where |
|---|---|---|
| Extension surface (`IrPlugin`, `PluginHost`, phases) | done | `plugins/mod.rs` |
| Two-layer registration + kotlinc `-Xplugin`/`-P` activation | done | `plugins/registry.rs`, `plugins/cli.rs` |
| Reliable diagnostics (native-sub / hosted / **unsupported=error**) | done | `plugins/registry.rs` |
| Serialization native plugin: `$serializer`+members, `serializer()`, per-field `childSerializers`, ABI-from-classpath | done (decl/shape) | `plugins/serialization.rs` |
| Annotation capture from source → plugin activates end-to-end | done | `parser.rs`, `plugins/mod.rs`, `tests/plugins_e2e.rs` |
| KSP round view over the resolved declaration headers | done (classifiers, annotations, modifiers, type parameters, supertypes; functions, properties, constructors, type aliases and the language's data and enum members, with their resolved types, in KSP's order; annotation arguments and defaults, use-site targets, parameter annotations, property accessors) | `ksp_round.rs`, `ksp_round/` |
| KSP host: KSP's API in a JVM over krusty's round view, multi-round, refusal of unserved members; classpath classes asked for by name during a round, from the library provider's declaration headers; Kotlin/JVM name mapping by kotlinc's class map; JVM signatures and names of source declarations | in progress | `crates/krusty-plugin-host/src/ksp/`, `crates/krusty-plugin-host/ksp-adapter/` |
| Real annotation-processor-**from-jar** run (codegen-host mechanism) | done (APT) | `tests/codegen_host_e2e.rs` |
| Toolchain **provisioning** (detect gradle/mvn/cs → fetch jars to folder) | done | `plugins/deps.rs`, `tests/ksp_provision_e2e.rs` |

KSP processors run in krusty's own KSP host: a JVM process implementing KSP's `Resolver` and `KS*`
nodes over the round view krusty builds from its declaration headers, with krusty driving the
rounds. The host refuses a processor that reaches a member it does not serve yet, and a build driver
then runs that module's KSP with KSP2. Real KSP2 is the oracle: the host's generated files and logs
are compared with KSP2's for the same processor and sources.

**Remaining distance to the stated bar — serialization conformance only:**

The extension surface is sufficient (it synthesizes the serializer); serialization conformance is
blocked **downstream of the surface** by core compiler capability. Proven concretely (round 8) by
trying to compile a HAND-WRITTEN `KSerializer` with krusty (`tests/fixtures/serialization/
ManualSerializer.kt`) — it fails on three core gaps, none about the plugin:

1. **object self-reference** — `object S { … S … }` failed to resolve `S` inside its own body; a
   `$serializer` references its own `INSTANCE`. **FIXED (round 9, gate-verified 0 FAIL):** a bare
   object name used as a value now resolves to the singleton.
2. ~~constructor overload matching with a `null` argument~~ **FIXED (round 10, gate-verified):**
   `PluginGeneratedSerialDescriptor(name, null, count)` now compiles (`LibraryType::ctor` matches a
   `null` arg against a reference parameter). (`ArrayList()` already worked with the JDK jimage.)
3. **`Json` round-trip resolution cluster** — several classpath resolution features, each resolve+emit:
   (a) static-field access on a classpath class (`Json.Default` itself fails to resolve);
   (b) companion-instance dispatch (`Json.encodeToString(serializer, value)` → call on the `Default`
   singleton, inherited from `StringFormat`); (c) companion extensions (`Int.serializer()`).
4. **the serializer object** — implements a generic interface (`KSerializer<Foo>`), has a `descriptor`
   property initializer, and a `decodeElementIndex` state-machine loop. NOTE: a **plugin-generated**
   serializer is built at IR level, so it BYPASSES the `is_simple_object` AST-lowering limit — the
   plugin must still emit correct IR bodies and be wired into the emit path.

Progress this session: blockers #1 (object self-ref) and #2 (ctor null-match) are **closed and
gate-verified (0 FAIL)**. Further probing surfaced MORE independent compiler gaps the serializer
needs, confirming this is multi-session core-compiler work:

5. **FQ resolution of an ambiguous-simple-name type** — `scan_types` drops a simple name that maps to
   multiple classpath internals (several `Encoder`/`Decoder` exist across the serialization jars), and
   type refs resolve via that simple-name map, so even fully-qualified
   `kotlinx.serialization.encoding.Encoder` fails to resolve (a JDK interface like `Runnable` and the
   concrete `PluginGeneratedSerialDescriptor` both resolve — it's specifically the ambiguous ones).
6. classpath **static-field read** (`Json.Default`), **companion-instance dispatch**
   (`Json.encodeToString`), **companion extensions** (`Int.serializer()`) — the Json cluster (#3),
   side-steppable via a real-kotlinc round-trip driver.
7. the **plugin codegen** itself (#4): emit a functional `$serializer` object implementing the generic
   `KSerializer` interface — `clinit`-built descriptor, encode calls, decode state machine, erased
   bridges — and wire `PluginHost` into the emit path.

Each of #5–#7 is a separate resolver/backend feature requiring its own 1303-test gate verification.
The conformance bar ("all 69 boxIr round-trips") additionally needs sealed/polymorphic/generic/
inline-class/contextual language support. This is a multi-day, multi-round track, not a single session.

### CORRECTED critical path (key insight)

The serialization plugin synthesizes the `$serializer` as **IR with full internal type names**, so it
**never goes through krusty's source type-resolver**. That means the plugin path **bypasses** gaps
#1, #2, #3, #5 — those only block compiling serializer *source* (a hand-written serializer, or FQ
type refs, which krusty's `ty_of_ref` also can't resolve). Rounds 9–10 (object self-ref, ctor
null-match) are real, gate-verified general improvements but are **not on the plugin's critical path**.

### STATUS UPDATE — serialization full ENCODE+DECODE round-trip is GREEN

Gap #7 is **closed for the flat case (both directions)**: krusty compiles `@Serializable class
Foo(val a: Int, val b: String)`, its plugin emits a **fully functional** `$serializer`, and a real
`kotlinc`-compiled driver round-trips it both ways against the **published `kotlinx-serialization`
runtime** — `Json.encodeToString(Foo.serializer(), Foo(1,"x"))` → `{"a":1,"b":"x"}`, and
`Json.decodeFromString` of both that and a non-default `{"a":42,"b":"hi"}` reconstructs the values.
Executed + verified green (`tests/serialization_roundtrip_e2e.rs`, `KRUSTY_SER_E2E=1`), box gate 0-FAIL.

#### Update — FULLY-IN-KRUSTY bidirectional round-trip (no kotlinc anywhere)

The round-trip now compiles **entirely in krusty**, driver included: `Json.encodeToString(Foo.serializer(),
Foo(7,"hi"))` THEN `Json.decodeFromString(Foo.serializer(), j)` then reads `back.a`/`back.b` — krusty
emits all of it, the JVM runs it against the published runtime, result `"hi7"`
(`tests/serialization_krusty_only_e2e.rs::serializable_class_round_trips_through_json_entirely_in_krusty`).

The decode half needed **front-end generic-return inference** for a classpath member whose return erases
to `Any`. `Json.decodeFromString` is a *member* `<T> T decodeFromString(DeserializationStrategy<? extends
T>, String)` — its return is the type variable `T`, erased to `Any`, so `back.a` failed as "unresolved
member on Any". Fix: at the companion-instance call site, when the resolved member's return is the erased
`kotlin/Any`, run `LibrarySet::instance_call_return` — it finds the member up the receiver's hierarchy
(accepting a SUBTYPE argument `KSerializer<Foo>` for the `DeserializationStrategy` parameter), unifies the
method's generic parameter signatures against the actual argument types (`unify_gsig` zips type arguments
positionally, so `KSerializer<Foo>`'s `<Foo>` binds `T` despite the parameter's different class), and
substitutes the generic return → `Foo`. The `Any`-only guard is load-bearing: a concrete return
(`encodeToString: String`) must keep its canonical `Ty::String`, not the re-derived `Obj("kotlin/String")`.
`serializer()` already returns `KSerializer<Foo>` carrying the type argument. Box gate 1716/0, additive.

What the plugin emits (and krusty's emitter accepts):
- the `$serializer` object implementing `KSerializer` + erased generic bridges;
- a `<init>`-built `PluginGeneratedSerialDescriptor` (`.addElement` per property), `getDescriptor`;
- `serialize`: drives the `CompositeEncoder` (`beginStructure`/`encode<T>Element` via each property's
  **public getter**/`endStructure`);
- `deserialize`: a real decode state machine — `beginStructure` → `while { i = decodeElementIndex;
  if i==-1 break; if i==k f_k = decode<T>Element(k) }` → `endStructure` → construct from field locals;
- `serializer()` accessor.

(The earlier "multi-session impossible" framing was over-pessimistic: the real-kotlinc-driver split
removed the Json gap and the emit primitives were already present. The verifier surfaced and we fixed
real bytecode bugs — abstract-forcing empty bodies, unreturned block values, private-field access vs
getters, ctor-receiver typing, local-slot declaration order, Unit-When statement discard.)

Update: the plugin is now **wired into the main compile path** (`krusty -cp <runtime> Foo.kt` emits a
working serializer in a normal invocation; box gate 0-FAIL), and the round-trip generalizes across the
primitive set + arbitrary field count (`Foo(Int,String)`, `Rich(Int,Boolean,Float,String)`).

Remaining for *full* conformance splits into two very different efforts:
- **Incremental serializer codegen** (on the proven foundation): 2-slot types (Long/Double),
  nullable/nested/richer types + real `childSerializers`/`decodeSerializableElement`.
- **The literal 69-case `testData/boxIr` corpus is NOT flat round-trips — it is an edge-case suite.**
  Surveyed: the *smallest* files use `suspend () -> Unit` property defaults, `@Polymorphic`,
  star-projections, contextual serializers, generics, sealed hierarchies. krusty cannot compile the
  `@Serializable` *classes themselves* (those language features) before any serializer logic runs. So
  "all 69 pass" is gated on krusty's **broad Kotlin language support** (suspend/polymorphism/generics/
  contextual/sealed) — months of core-compiler work, **independent of the extension surface**. Running
  the corpus also needs either gap #3 (krusty compiling the `Json` `box()` drivers) or a per-file
  split-compile harness.

The working encode+decode round-trips prove the **extension surface and serializer codegen are
sufficient** — the goal's "show the surface is enough" is demonstrated by two extensions with real
executed tests (KSP-from-jar + functional serialization). The 69-corpus "all pass" is a separate
language-coverage milestone, not an extension-surface gap.

### MEASURED conformance survey (2026-06-24, post encode/decode/companion + member-return inference)

Ran krusty's front end over all 69 `boxIr` files (single-file subset; multi-`// MODULE:`/`// FILE:`
skipped) with `kotlin-stdlib` + `kotlinx-serialization-{core,json}` + JDK modules on the classpath.
**9/69 now COMPILE** (front end) — up from the old audit's **0/69**, attributable to companion-instance
resolution, the encode/decode plumbing, and the erased-generic-member-return inference landed this arc:
`constValInSerialName, contextualByDefault, inlineClasses, intrinsicsNonReified,
intrinsicsStarProjections, multiFieldValueClasses, polymorphic, starProjectionsSealed, uuidSerializer`.

Of those 9, runtime `box()` status: **`constValInSerialName` now PASSES** (the first fully-green corpus
file) — `@SerialName` support landed: the parser now captures annotation ARGUMENT expressions (alongside
names) on constructor properties (`Param`/`PropParam.annotation_args`), `ir_lower` const-folds the value
(`@SerialName("$prefix.bar")` with `const val prefix` → `"foo.bar"`, depth-bounded against cyclic
`const val`s) into `IrClass.serial_names`, and the serialization plugin uses it for the descriptor
element name / JSON key. The other 8 compile-OK files fail at runtime needing custom/polymorphic/sealed/
value-class serializers or reflection.

**Enum serializer landed** (krusty-only e2e green): a `@Serializable enum`'s `serializer()` returns a
runtime `EnumSerializer(name, E.values())` (not a generated `$serializer`) — `E.B` round-trips as `"B"`.
Also a GENERAL emit fix: `emit_enum_class` now honors `is_static` (a synthetic static member like
`serializer()` was emitted as an instance method → `IncompatibleClassChangeError` on `E.serializer()`).
The corpus `enumsAreCached` file needs more (the `GeneratedSerializer` cast, `childSerializers` content,
`@SerialName` on enum entries, enum-entry-annotation parsing) — plain enum serialization is the core.

**Value-class FIELD landed → `inlineClasses` green (4th corpus file).** krusty unboxes a `@JvmInline
value class`-typed field to its underlying (`Holder.f: Foo` → `int`), so the serializer treats such a
field AS its terminal underlying (`value_class_underlying`, recursive) — `encodeIntElement` → `{"f":42}`
(same JSON as kotlinc's inline serializer), consistent with the unboxed slot. Plugin-level fix (the
runtime-only `inlineClasses` half; the `descriptor.isInline` half is the value-class serializer below).

**Value-class serializer landed** (krusty-only e2e green; a `@JvmInline value class`'s `$serializer`
uses `InlinePrimitiveDescriptor(name, <Underlying>Serializer.INSTANCE)` so `descriptor.isInline==true`,
and serialize/deserialize go through `encodeInline()/decodeInline()` — `Foo(42)` round-trips as bare
`42`). Gated to a directly-supported primitive/String underlying. The corpus `inlineClasses` file
additionally nests a value class as a FIELD of a normal class, which fails on krusty's value-class
field-representation ambiguity (boxed-vs-unboxed) — a core-compiler issue independent of the serializer.

**`@Serializable(with = X::class)` landed** (greens `contextualByDefault` + `polymorphic`, box()=OK):
`serializer()` returns an instance of the explicit serializer `X` — `new X(getOrCreateKotlinClass(C.class))`
(`ContextualSerializer`/`PolymorphicSerializer` take the class's `KClass`; their descriptors carry the
right `SerialKind`) instead of a generated `$serializer`. Plumbing: ClassDecl/`IrClass.custom_serializer`
(annotation class-literal arg, resolved via `class_names`). Two GENERAL interface bugs fixed en route: a
`static` method on an interface emits `public static` (not the illegal `final`), and a `CrossFile`
invokestatic to an interface uses an `InterfaceMethodref` constant.

**Reified serializer form landed** (krusty-only e2e green): `Json.encodeToString(x)` /
`Json.decodeFromString<C>(s)` (no explicit serializer) are `reified inline` — uncallable directly
(`UnsupportedOperationException`). `ir_lower::try_reified_serial` desugars them to the 2-arg member with
a synthesized `C.serializer()` (the way kotlinc's inliner would); `resolve::reified_type_arg` types the
decode result from the explicit `<C>`. This is the form ~20 corpus files use — but each ALSO needs a
second feature (Map/sealed/value-class/reflection/`buildJsonObject`), so no NEW corpus file greens from
reified alone; the capability is proven by `serialization_krusty_only_e2e::reified_serializer_round_trips`.

First-blocker histogram for the 38 that DON'T compile (top entries): `unresolved 'Encoder'`/`'Decoder'`
(7 — custom `KSerializer` objects, also need interface-body abstract members), `elementDescriptors`/
`getElementName` SerialDescriptor introspection (4), reflection (`typeOf`, `parameters`, class-literal
forms), annotations with array members, default arguments referencing other parameters, enum members,
contextual/`@Serializable(with=)`. Each is an independent language/stdlib feature; "all 69" remains a
multi-feature roadmap. **Nearest single win: annotation-argument capture → `@SerialName` →
`constValInSerialName` green.** (Survey is reproducible; not yet a committed test harness.)

#### Update (2026-06-24) — committed survey harness + property-level `@Serializable(with=)` → 5/69 GREEN

The corpus survey is now a committed, reproducible script — `ser-survey.sh` (run from the worktree):
drives every single-file `boxIr` case through `krusty -d … -cp …`, javac's a `<Facade>.box()` launcher
(JVM facade capitalizes the file-name initial + honors a `package` decl), runs it on the published
runtime, and asserts `box() == "OK"`. Current tally: **5 PASS / 42 FAIL** (single-file subset) —
`constValInSerialName, contextualByDefault, customFixedNonSerializableArguments, inlineClasses,
polymorphic`.

**New this round: per-property `@Serializable(with = X::class)` element serializers** (greens
`customFixedNonSerializableArguments`, box()=OK). A `@Serializable(with=X)` annotation on a *constructor
property* (not the class) now routes that element through an instance of `X`: `IrClass.field_serializers`
(`(prop, serializer_internal)`, populated by `ir_lower::field_serializers_of`, mirroring
`custom_serializer_of` but per field) is consumed in the plugin's `childSerializers()` builder — it emits
`new X()` (no-arg class serializer) or `X.INSTANCE` (object serializer), wrapped `.nullable`
(`BuiltinSerializersKt.getNullable`) for a nullable property so the element descriptor's `serialName`
gains the trailing `?` (`"AnyMap?"`). This unblocks descriptor introspection
(`descriptor.getElementDescriptor(i).serialName`) that previously NPE'd on a null element serializer.
Test: `serialization_krusty_only_e2e::property_level_custom_serializer_introspection_in_krusty`. Box gate
**1741/0** (additive — property-level custom serializers don't appear in the main box corpus). Known
limitation (documented in code): a property serializer with a *parameterized* constructor isn't handled
(the corpus uses only no-arg class / object serializers).

#### Update (2026-06-24) — sealed/polymorphic serializer → main box gate +4 (1741 → 1745)

A `@Serializable sealed class` / `sealed interface` base now generates a `serializer()` returning a runtime
`SealedClassSerializer(serialName, Base::class, [Sub::class…], [Sub.serializer()…])` over its direct
`@Serializable` subclasses (found by `superclass == base` or `interfaces.contains(base)`), instead of an
empty `$serializer` — so `Json.encodeToString(Base.serializer(), A(1))` emits the polymorphic form
`{"type":"A","x":1}` (default `"type"` discriminator = each subclass's `serialName`). New
`IrClass.is_sealed` (threaded from `ast::ClassDecl.is_sealed`); the plugin skips both `$serializer`
generation and `transform_bodies` for a sealed base. Test:
`serialization_krusty_only_e2e::sealed_class_polymorphic_serializer_in_krusty`. **Main box gate 1741 → 1745
(+4), 0 FAIL** (sealed `@Serializable` bases in the main corpus now serialize). No NEW *serialization*-corpus
green alone — the corpus sealed files additionally need sealed-INTERFACE IR lowering
(`sealedInterfaces`/`polymorphicTypeParameter`: "construct not yet supported"), `data object` parsing
(`serializerFactory`), or the `elementDescriptors` extension property (`starProjections`) — each a separate
feature. The sealed serializer foundation itself is proven by the e2e test + the +4 main-gate lift.

#### Update (2026-06-24) — reified `serializer<T>()` + `data object` → corpus 6/69, main gate 1746

Two changes greened corpus `serializerFactory` (its `box()` returns "OK" unconditionally — it only checks
that `serializer<T>()`/`T.serializer()` are callable for object/enum/sealed/plain `@Serializable` kinds):
(1) **reified free function `serializer<T>()`** (`kotlinx.serialization.serializer`) is a `reified inline`
that throws if called directly — `ir_lower`'s free-function arm now desugars it to `T.serializer()` (via
`serializer_crossfile`) for a `@Serializable` T, the way kotlinc's inliner does (mirrors the existing
`encodeToString<T>`/`decodeFromString<T>` desugar); (2) **`data object` parsing** — the top-level and
nested `data` decl arms now dispatch to `parse_object()` when followed by `object` (was `class`-only →
"expected a top-level declaration"). **Serialization corpus 5 → 6/69; main box gate 1745 → 1746 (+1, a
`data object` main-corpus file)**, 0 FAIL. Test:
`serialization_krusty_only_e2e::reified_serializer_free_function_and_data_object_in_krusty`.

#### Update (2026-06-25) — classpath extension-property resolution → main gate 1746 → 1748

A classpath EXTENSION property read `recv.x` (whose getter is a top-level static `get<X>(recv)`) now
resolves and lowers: `check_member` (after members / user-ext-props / library getters — tried LAST so it
never shadows a real member) calls `resolve_callable("get<X>", Some(recv), …)`; on a hit it records
`(owner, method, descriptor)` in `TypeInfo.ext_prop_calls` and returns the getter's return type, and
ir_lower's `Expr::Member` arm emits `invokestatic owner.get<X>(recv)`. A boolean `isFoo` property keeps its
name (mirrors the library-getter rule). Example: `descriptor.elementDescriptors` /
`descriptor.elementNames` → `SerialDescriptorKt.getElementDescriptors|getElementNames(descriptor)`. Broadly
useful (ANY classpath extension property, e.g. `List.indices`): **main box gate 1746 → 1748 (+2), 0 FAIL**.
Test: `serialization_krusty_only_e2e::descriptor_element_names_extension_property_in_krusty`. This unblocks
the FRONT END of the `elementDescriptors` corpus cluster (classSerializerAsObject, multipleGenericsPolymorphic,
starProjections — starProjections now compiles + runs); each still needs a further feature (generic/
polymorphic type-parameter serializers), so no NEW serialization-corpus green from this change alone.

#### Correction (2026-06-25) — survey was UNDERCOUNTING: real corpus is 7/69, not 6/69

`ser-survey.sh` omitted `$JAVA_HOME/lib/modules` from the compile classpath. The Kotlin builtin collection
interfaces (`kotlin/collections/List`/`Map`/…) are SYNTHETIC — no `.class` in any jar — so their members
resolve only via the mapped `java/util/*` types (`to_jvm_internal` already maps `kotlin/collections/List` →
`java/util/List`), which requires the JDK modules on the classpath; likewise any file referencing a `java.*`
type. Without the modules, krusty's front end couldn't resolve those, so the survey reported FALSE failures
(like the earlier facade-capitalization bug). With `$JAVA_HOME/lib/modules` added to the survey cp,
**externalSerialierJava also passes → 7/69** (it needs `java.net.URL`). krusty itself was always correct —
only the ad-hoc survey was wrong. GREEN (7): constValInSerialName, contextualByDefault,
customFixedNonSerializableArguments, externalSerialierJava, inlineClasses, polymorphic, serializerFactory.
The remaining 40 single-file cases fail on deep features: generic/polymorphic type-parameter serializers
(starProjections/intrinsicsStarProjections — a `Box<T>` field needs a per-type-param `KSerializer` ctor +
`PolymorphicSerializer`), reflection (`typeOf`, `serializer(typeOf<T>())`, annotation instantiation),
multi-field value classes, ctor default-args.

#### Update (2026-06-25) — generic type-parameter serializers ($serializer-as-class)

A generic `@Serializable class C<T…>` now generates a `$serializer` that is a CLASS (not a singleton
object), with one `KSerializer` constructor argument per type parameter — stored in fields `typeSerial0..N-1`
(field indices `1..=N`; `descriptor` stays field 0). `childSerializers`/`serialize`/`deserialize` route a
type-parameter-typed property (`val boxed: T`) through `this.typeSerialK` instead of a fixed serializer, and
`C.serializer(KSerializer…)` returns `new C$serializer(args)`. New `IrClass.type_params` (full type-param
name list — `type_param_bounds` lists only non-`Any` bounds, so it's insufficient), threaded from the AST;
the checker signature phase declares `serializer(KSerializer×N)`; the accessor-call lowering passes the arg
serializers; `ty_descriptor` erases a type-param property's `kotlin/Any` getter to `Ljava/lang/Object;`.
Verified: monomorphic `Box.serializer(Inner.serializer())` round-trips `{"boxed":{"n":5}}`
(`serialization_krusty_only_e2e::generic_class_serializer_in_krusty`). **Main box gate 1748/0 (gated on
type-params — no regression); the 7 ser-corpus greens hold.** No NEW corpus green yet: the generic-corpus
files (starProjections, genericBaseClass\*, polymorphicTypeParameter) additionally need caller-side type-arg
serializer derivation for a NESTED generic field (`Box<*>`/`Box<Int>` as a property), star-projection →
`PolymorphicSerializer`, and decode-side generic-return inference (`decodeFromString(C.serializer(t), s)`
currently types the result `Any`). The generic-serializer foundation itself is proven by the e2e test.

#### Update (2026-06-25) — nested generic field serializers → main gate 1748 → 1750

A class with a NESTED generic field (`Holder(val b: Box<Int>)`) now derives the element serializer
`Box.serializer(IntSerializer.INSTANCE)` (caller-side type-argument derivation). Two pieces: (1) a generic
field's type arguments are re-attached to its `IrType::Class.type_args` at the IR field-build site by reading
the property's source `TypeRef.targs` straight from the AST (`ty_of`/`ty_to_ir` erase generic args for a
general `Obj`; descriptors still erase, so this is additive field-only metadata); (2) `element_serializer_expr`
recursively builds a property's element serializer — generic `Foo<A…>` → `Foo.serializer(<A ser>…)`
(invokestatic the generic accessor), non-generic nested → `Foo$serializer.INSTANCE`, builtin →
`…Serializer.INSTANCE` — wired into childSerializers/serialize/deserialize (deserialize gates on a
non-mutating `can_derive_element_serializer` so it stubs cleanly rather than emit a `null` element
serializer). Verified: `Holder(val b: Box<Int>)` → `{"b":{"boxed":7}}`. **Main box gate 1748 → 1750 (+2),
0 FAIL** (the field-type-args metadata lets a few generic-field box tests recover their element type). Test:
`serialization_krusty_only_e2e::nested_generic_field_serializer_in_krusty`. The generic *corpus* files
(generics, genericBaseClass\*) still additionally need default values, sealed-parametrized interfaces, and
decode-side member access — so no NEW ser-corpus green from this alone; corpus stays 7/69.

#### Update (2026-06-25) — default values, step 1: descriptor `isOptional`

A primary-constructor property with a CONSTANT default (`val b: Int = 5`, `val t: String? = null`) is now
marked an OPTIONAL descriptor element (`addElement(name, isOptional=true)`), matching kotlinc's ABI —
`descriptor.isElementOptional(i)` reports it. New `IrClass.field_defaults: Vec<Option<IrConst>>` (parallel
to fields; the const-folded default via `const_default_of` — null/int/long/bool/double/float/char/string
literals; `None` for no-default or a non-constant default), consumed by the descriptor builder. serialize/
deserialize are UNCHANGED this round (so no encode behavior change / no regression — encode was and stays
always-emit). **Main box gate 1750/0**, 19 e2e (new: `default_value_descriptor_is_optional_in_krusty`). This
is step 1 of full default-value support; the remaining steps (each its own round) are ENCODE-omission
(`if (shouldEncodeElementDefault(desc,i) || value.x != default) encode…`, wrapping each element in an
`IrWhen`; comparison via `RefNe` for a null default / `PrimitiveBinOp Ne` for a primitive) and DECODE
(the `seen` bitmask + a synthesized `C(int seen, …fields, SerializationConstructorMarker)` mask
constructor that fills omitted optionals from their defaults). Only both-directions-complete unlocks the
default-value corpus files (generics.kt etc., which also need sealed-parametrized + decode member access).

#### Update (2026-06-25) — default values, step 2: encode-omission

serialize now OMITS an optional element (constant default) when it still equals the default, matching
kotlinc's `encodeDefaults=false`: in the serialize per-field loop, the field's pushed encode call is wrapped
in `IrExpr::When { [(cond, encode)] }` where `cond = c.shouldEncodeElementDefault(descriptor, i) ||
value.getX() != default` (both `IrExpr::PrimitiveBinOp`; `Or` + `Ne`; the default is `Const(field_defaults[i])`).
`Ne` covers all cases — a null default → JVM null-check, a primitive → `if_icmpne`, a reference → `areEqual`.
The getter is re-read for the comparison (a `@Serializable` property has a side-effect-free auto accessor, and
kotlinc's `write$Self` also reads the field twice). Verified: `C(val a:Int, val b:Int=5, val t:String?=null)` →
`C(1)` encodes `{"a":1}`, `C(1,9,"hi")` encodes the full object. **Main box gate 1750/0** (no regression — the
wrap only fires for a field with a constant default). Test:
`serialization_krusty_only_e2e::default_value_encode_omission_in_krusty`. Remaining step 3 = DECODE (the
`seen` bitmask + `SerializationConstructorMarker` mask constructor) before a default-value corpus file greens.

#### Update (2026-06-25) — default values, step 3: decode (COMPLETE for constant defaults)

deserialize now initializes each optional field's decode local to its CONSTANT default value (instead of the
type's zero/null). An element omitted from the input is never returned by `decodeElementIndex`, so its local
keeps the default and the normal constructor `new C(locals…)` reproduces it — the const-default equivalent of
kotlinc's `seen`-bitmask + `SerializationConstructorMarker` fill, with NO synthetic constructor. The folded
literal is widened to the field's numeric type (`val n: Long = 5` parses `5` as `Int`; `widen_const_to` stores
it as `Long`/`Double`/`Float` to match the local's slot width — a reviewer-caught latent bug). Verified:
`decodeFromString(C.serializer(), "{\"a\":1}")` → `C(1, 5, null)` (and `Long`/`Double` defaults).
**Default values are now COMPLETE for constant defaults (encode-omission + decode-fill). Main box gate
1750 → 1755 (+5, 0 FAIL)** — default-value `@Serializable` classes in the box corpus now round-trip. Tests:
`default_value_decode_fills_default_in_krusty` (+ encode/isOptional). The remaining limitations are NON-const
defaults (computed initializers, which DO need the `seen`-mask + mask ctor) and the default-value *corpus*
files' OTHER needs (sealed-parametrized interfaces, decode-side erased-member access, `C()` ctor-default-args).

#### Update (2026-06-25) — classpath-typed fields → corpus 8/69, main gate 1755 → 1760

`ty_of` (ir_lower's `TypeRef`→`Ty`) resolves only file-local classes + built-ins, so a CLASSPATH-typed
field (`kotlin.uuid.Uuid`, `java.net.URL`, resolved via an import) erased to `Any` — its field/ctor/getter
became `Object`. New `Lowerer::field_ty` falls back to the classpath-aware `ty_ref` (resolving a non-nullable
copy; the caller re-applies nullability) when `ty_of` yields `Any`; BOTH `ctor_fields` (field decl) and
`ctor_args` (ctor param + putfield) use it, so decl/param/getter agree on the concrete type. The
serialization plugin gains `Uuid`→`kotlinx/serialization/internal/UuidSerializer` as a builtin element
serializer + a non-null `encodeSerializableElement` branch for a builtin-ref element. **Corpus uuidSerializer
greens → 8/69; main box gate 1755 → 1760 (+5, 0 FAIL)** — classes with classpath-typed fields across the
box corpus now get correct field/ctor/getter types (net win, no regression). Tests:
`classpath_typed_field_serializer_in_krusty` (+ a nullable `Uuid?` variant verified). GREEN (8):
constValInSerialName, contextualByDefault, customFixedNonSerializableArguments, externalSerialierJava,
inlineClasses, polymorphic, serializerFactory, uuidSerializer.

#### Update (2026-06-25) — star-projection → PolymorphicSerializer → corpus 9/69

A `Box<*>` field (the `*` parses to an erased `Any` type argument) on a generic `@Serializable Box<T : E>`
now derives `Box.serializer(PolymorphicSerializer(E::class))` for its element — the `*` argument's descriptor
`serialName` is `kotlinx.serialization.Polymorphic<E>`. In `element_serializer_expr`, the generic-arg loop
builds `PolymorphicSerializer(<base class's type-param bound>::class)` (`build_polymorphic_serializer`) for an
erased-`Any` argument, GATED on a non-`Any` bound so an unbounded explicit `Box<Any>` (indistinguishable from
`*` after `ty_of` erases reference nullability) isn't wrongly captured. `can_derive_element_serializer`
mirrors the gate. **Corpus starProjections greens → 9/69; main box gate 1760 → 1761 (+1, 0 FAIL).** Test:
`star_projection_polymorphic_serializer_in_krusty`. GREEN (9): + starProjections.

#### Update (2026-06-25) — sealed-typed fields → main gate 1761 → 1763

A field whose declared type is a sealed `@Serializable` base (`W(val b: Base)`) now derives `Base.serializer()`
(a runtime `SealedClassSerializer`, via CrossFile invokestatic) as its element serializer — a sealed class has
NO `$serializer`, so `element_serializer_expr` previously returned `None` → a null element serializer → NPE.
The check is gated on the generated `serializer()` accessor existing (the class IS `@Serializable`), so a
plain non-serializable sealed type isn't mis-called (reviewer-caught). `can_derive_element_serializer` mirrors
it. **Main box gate 1761 → 1763 (+2, 0 FAIL)** — sealed-typed-field classes in the box corpus now serialize.
Test: `sealed_typed_field_serializer_in_krusty`. No NEW ser-corpus green (starProjectionsSealed etc. need
GENERIC sealed + star combined; `Class.serializer()` here is the no-arg non-generic-sealed form).

#### MILESTONE — full `Json.encodeToString` round-trip compiles+runs ENTIRELY in krusty (no kotlinc)
`Json.encodeToString(Foo.serializer(), Foo(1,"x"))` → `{"a":1,"b":"x"}` for a `@Serializable class Foo`,
compiled AND run by krusty alone (commits 44712a6 + ab67425, test `serialization_krusty_only_e2e`). This
exercises the whole surface through krusty's own front end + backend: the plugin's `$serializer`, the
`serializer()` accessor made checker-visible by a **signature phase** (resolve.rs adds a static
`serializer(): KSerializer<C>` for `@Serializable`) + **static-call lowering** (`invokestatic
C.serializer()` by signature; the plugin fills the method before emit), the **classpath
companion-instance call** `Json.encodeToString` (= `Json.Default.encodeToString`), and **subtype-aware
overload matching** (`KSerializer` ⊂ `SerializationStrategy`). DECODE next: `decodeFromString` returns
`T` erased to `Any` — needs argument-based generic inference (`T` from the `DeserializationStrategy<T>`
arg; krusty does receiver-based substitution today, not argument-based). Neither decode nor this encode
milestone moves the 0/69 reflection/generics/sealed corpus — that remains the language roadmap above.

#### Implemented so far (rounds 12–19, all gate-verified 0-FAIL, real JVM round-trips)
Full primitive set (Int/Long/Boolean/Float/Double/String, incl. 2-slot locals) + **nested
`@Serializable` composites** (`encodeSerializableElement`/`decodeSerializableElement` with the nested
type's krusty-generated `$serializer.INSTANCE`) + **nullable elements — both reference (`String?`) and
primitive (`Int?`/`Long?`/`Boolean?`/…)** via `encode/decodeNullableSerializableElement` against the
builtin `{String,Int,Long,…}Serializer.INSTANCE`, encode+decode (present *and* `null`, e.g.
`{"a":2,"b":null}` and all-null `{"a":null,"b":null,"c":null}` round-trip), arbitrary field count,
plugin wired into the main compile path. (Nullable primitives are lowered to their boxed fq name —
`Int?` → `java/lang/Integer` — so the getter/field/local are already references; `slot_width` accounts
for boxed `Long?`/`Double?` being one slot, not two.) **Nullable nested composites (`Inner?`)** also
round-trip — the nullable variant shares the non-nullable element call's descriptor, so it's a method
name swap (`encode/decodeNullableSerializableElement`) over the nested `$serializer.INSTANCE`.

#### The classpath static-field brick — BUILT (round 19)
The previously-blocking gap ("no IR node to getstatic a *classpath* object's `INSTANCE`") is closed: a
new `IrExpr::ExternalStaticInstance { owner, ty, field }` getstatics a classpath class's static
singleton by internal name (vs `StaticInstance`, which resolves a krusty `ClassId`). It emits in
`ir_emit` (getstatic + `value_ty`); IR walkers fall through their `_` arms correctly (getstatic pushes
no stackmap frame). This unblocked nullable reference elements — the element serializer
(`kotlinx.serialization.internal.StringSerializer.INSTANCE`, verified public/getstatic-able) is now a
real reference passed to `encode/decodeNullableSerializableElement`.

#### Definitive 69-corpus audit (2026-06-24) — every file's FIRST blocker
Ran krusty over all 69 `boxIr` files (stdlib + kotlinx-serialization-{core,json} on `-classpath`).
Result: **0/69 even COMPILE** (front-end, before any box() run). First-blocker histogram:

| blocker | files | nature |
|---|---|---|
| `unresolved reference 'Json'` | **14** | bare `Json` = its companion `Default` (a `static Json$Default Default` field); krusty doesn't resolve a CLASSPATH class's companion via the bare class name (gap #3). Highest single lever. |
| `unresolved reference '<T>'` (generics) | ~10 | generic `@Serializable class C<T>` / type-param element serializers |
| `unresolved reference '<Type>'` (other) | ~8 | `PrimitiveKind`, `encodeDefaults`, user types in multi-`// FILE:` blocks |
| parser: `expected an expression / top-level decl / type / object name` | ~9 | annotation arrays, local @Serializable, `serializer()` factory forms |
| custom serializer / `@Serializable(with=…)` / contextual | ~6 | `unresolved member`/`function`, descriptor introspection |
| sealed / polymorphic | ~4 | `sealedInterfaces`, `polymorphic*`, `PolymorphicSerializer` |
| reflection / `@SerialInfo` annotation-impl | ~3 | `serialInfo`, `enumsAreCached` (EnumSerializer identity) |
| value/inline classes, callable refs, `by` delegation, multi-module, expect/actual | ~rest | each its own language feature |

**Conclusion (authoritative):** the 69-corpus needs a STACK of features together — Json/companion
resolution + generics + custom/contextual serializers + sealed + polymorphic + reflection +
descriptor introspection + several parser gaps. **Every file has ≥1 blocker from this stack, and the
simple ones have several** — so no single bounded fix moves 0/69 → 1/69. This is a multi-session
language roadmap, not an extension-surface gap. (Raw per-file data: `/tmp/ser_errs.txt` at audit time;
reproduce by compiling each `boxIr/*.kt` with the serialization runtime on `-classpath`.)

#### Next bricks (highest leverage first, by the audit)
- **Classpath companion-object resolution (`Json` = gap #3, 14 files):** resolve a bare classpath
  class name to its companion instance (`getstatic C.Default`/`.Companion`) + members. General Kotlin
  feature, not serialization-specific. Won't make a file fully pass alone (secondary blockers) but is
  the single biggest first-blocker.
- **Default values (`val a: Int = 5`):** the `seen` bitmask — `addElement(name, isOptional=true)`, the
  synthesized `C(int seen, …fields, SerializationConstructorMarker)` constructor, decode-from-mask.
- Then enum/collection (`ListSerializer`, `EnumSerializer`)/generic/sealed serialization, then the
  language features for the rest of the 69-corpus.

The plugin's critical path is **gap #7 alone**: the plugin must build correct IR for the `$serializer`
(an `object` implementing the generic `KSerializer<Foo>` interface — `descriptor` field initialized in
the object's `<init>`/`<clinit>` via `New(PluginGeneratedSerialDescriptor, ctor_desc)` + `addElement`
calls, `serialize` via `invokeinterface` `beginStructure`/`encode*Element`/`endStructure`,
`deserialize` via a `decodeElementIndex` loop, `childSerializers` of builtin serializer singletons,
**plus the erased generic bridges** `serialize(Encoder, Object)` / `deserialize(Decoder): Object`),
and krusty's emitter must accept all of it. Then a **real-kotlinc-compiled `box()` driver** does the
Json round-trip against krusty's classes (eliminating the Json cluster #3). This is one focused
codegen track — substantial, but a single track, and the emit primitives (objects, interface calls,
`while`/`when`, external `New`, bridges) largely exist. The next session should target gap #7 directly.

Plus: real `serialize`/`deserialize` bytecode bodies and wiring the plugin into the emit path. And the
full 69 `testData/boxIr` corpus additionally needs sealed/polymorphic/generic/inline-class/contextual
support outside krusty's IR subset (gate 1303/7351). This is multi-day **core-compiler** work, not
surface work. `tests/serialization_conformance.rs` encodes the end-state as an `#[ignore]`d round-trip
test (executable spec) plus a guard test that flips when the blockers close.

This document and the tests state these boundaries explicitly rather than implying the bar is met.
