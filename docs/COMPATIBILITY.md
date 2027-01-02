# Compatibility policy

krusty compiles Kotlin for each platform: the JVM, Kotlin/Native, Kotlin/Wasm (`wasm-js` and
`wasm-wasi`). That platform's own kotlinc is the oracle for what a program does, and krusty
models each supported release of it exactly, including where kotlinc is wrong or where one
platform's kotlinc behaves differently from the JVM's.

What a compilation does by default depends on the platform:

- **The JVM is kotlinc-compatible by default.** A program behaves as kotlinc compiles it, including
  its defects. `-Xfix-kotlinc-defects` and `-Xjvm-platform-behavior` correct them.
- **Kotlin/Native and Kotlin/Wasm follow the language and the declared library contracts by
  default.** Every defect and platform behavior of their kotlinc is fixed, so a program does what
  the language and the documentation say. `-Xkotlinc-compatible` reproduces kotlinc's defects and
  platform behaviors, and the quirk keys then fix only the quirks they name. Kotlin/Wasm has no
  compiler entry point of its own yet; the in-process lanes keep reproducing kotlinc, and a future
  entry point applies the default (`QuirkFixes::contract`).

Native also leaves out some runtime details by default (below); `-Xkotlinc-native-runtime` reproduces
those, so a program that depends on kotlinc-native's exact runtime asks for both keys.

## Quirks

Every behaviour of a reference release that the language rules do not settle is one named `Quirk` in
`crates/krusty-core/src/kotlin_version/quirks.rs`. The entry records which releases have it and what
kind of quirk it is. No other code compares versions or platforms to decide a behaviour; it asks the
compilation's quirk profile.

- **Output details** are metadata stamps, debug names and diagnostic wording. They are always
  reproduced and no key changes them.
- **Defects** are cases where kotlinc compiles a program wrongly: it rejects valid code, computes a
  wrong value, or binds a call the language rules bind otherwise. `-Xfix-kotlinc-defects` fixes
  them. The program then compiles as the release that fixed the defect does, or as the language
  rules say when no release has fixed it yet.
- **Platform behaviors** are cases where a Native or Wasm kotlinc, or that platform's standard
  library, behaves differently from the JVM for the same program. Examples are the order in which
  classes initialize, when an array literal reads its spreads, the magnitude of `String.compareTo`,
  the exception a reversed `StringBuilder` range throws, and whether `as` to a suspend function type
  checks for suspension. `-Xjvm-platform-behavior` gives the JVM's behaviour instead.

Each key also takes a comma-separated list of quirk names
(`-Xjvm-platform-behavior=StringCompareToAnswersOnlyTheSign`) to switch off only those quirks.
Gradle builds set the same keys through `krusty.fixKotlincDefects` and `krusty.jvmPlatformBehavior`.

## The Native runtime

krusty's Kotlin/Native runtime is its own and is fast by default. Where a kotlinc-native program
can observe something Kotlin does not promise, krusty may answer differently when that is faster.
The class behind a `List` is such a thing: Kotlin promises that `listOf(x)` is a `List`, and not
that it can be cast to `MutableList` and added to, which kotlinc-native's happens to allow for one
element and not for two.

- **Native runtime details** are these differences. Each is a named quirk of kind `NativeRuntime`,
  left out by default. `-Xkotlinc-native-runtime` reproduces all of them, and
  `-Xkotlinc-native-runtime=SingleElementListIsArrayList` only the ones named. A boxed scalar has
  no identity in Kotlin, so a scalar read out of a box and stored again reuses that box
  (`NativeUnboxedScalarIsReboxed`) where kotlinc-native allocates a second one once a variable of a
  primitive type has held the scalar. A program that
  depends on such a detail compiles unchanged with the key.
- `NativeBoxedLocalsAreIdenticalByValue`: kotlinc-native 2.4.21 tests `a === b` between two locals
  that hold boxes of a scalar by the scalars, so a number read out of a box and boxed again is
  identical to it; 2.5.0 tests the boxes. The key reproduces the fold for the releases that have it. A
  box that came out of a call, a field or a cast expression is tested as it is.
- `NativeListKeepsBoxedInts`: a runtime `ArrayList<Int>` keeps its numbers in a primitive array, so a
  box added to it is not the box a read answers (`===`). Kotlin promises nothing about the identity
  of a boxed number; the key restores kotlinc-native's, with the list keeping the boxes.
- `NativeLibraryLoopHandsOnTheBoxItRead`: an expanded library loop such as `filter` reads an element
  as its number and boxes it for the destination, so the destination's box is not the receiver's
  (`===`); the key restores kotlinc-native's, with the loop handing on the box it read.
- Only a difference a program can observe is a quirk. A change that affects speed or memory alone
  needs no entry and no key.
- A boxed primitive and a boxed value class have no identity a program can rely on. Whether two
  boxes of equal values are the same object under `===`, and whether a value keeps one box as it
  moves through `Any`, a generic or a nullable type, is not promised, so krusty may box, unbox and
  share such values wherever that is faster. Every other object keeps its identity, a `data` class
  instance included: `===` on it, and a write through one reference being seen through another,
  are the same in both modes.
- What Kotlin documents stays the same in both modes: the values a program computes, the exceptions
  the language and the library document, and the order of evaluation.

The JVM and Kotlin/Wasm are not affected. JVM class files stay byte for byte kotlinc's.

## Checks a platform leaves out

Some platform behaviors are checks that a platform's kotlinc does not make. An example is a call on
a `null` that an unchecked cast let through: the JVM throws `NullPointerException`, and
kotlinc-native's program crashes. On Native and Wasm krusty gives the JVM's behaviour by default, as
for any other platform behavior, and `-Xkotlinc-compatible` reproduces the platform. krusty does not
leave out a check to gain speed unless some kotlinc leaves it out too.

The JVM's behaviour may be realized in two ways, chosen by who owns the process; the result never
differs. An explicit compare and a branch works everywhere and is what krusty emits now. The
fault-based form is the design for executables:

- An executable krusty links lets the access fault and turns the fault into the exception, as
  HotSpot and Go do. Each access that relies on this is recorded, and the signal handler raises the
  exception only for a faulting instruction in that record. A fault anywhere else, such as in a C
  library the program links (OpenSSL, glibc), is passed to the handler installed before krusty's, or
  crashes as it would without krusty. The handler runs on its own signal stack and only redirects
  the faulting thread to code that throws, so nothing is thrown from inside the signal.
- A library krusty builds for another program to load does not own that program's signals, so it
  checks explicitly with a compare and a branch.

## How this is tested

- Every defect and every platform behavior has a program in `tests/kotlinc_defects_e2e.rs`. The test
  checks that each platform's kotlinc still behaves as the table says, that krusty reproduces it
  where it is kotlinc-compatible (the JVM by default, Native with `-Xkotlinc-compatible`), that the
  key gives the JVM's or the fixed behaviour, and that Native gives the fixed behaviour by default. A kotlinc release that changes
  the behaviour fails this test, and the table's release range is updated with it.
  `tests/wasm_kotlinc_defects.rs` does the same for Kotlin/Wasm in process.
- Every Native runtime detail has a program in `tests/kotlinc_native_runtime/`, run by the same
  test file. It checks that kotlinc-native has the detail, that krusty leaves it out by default,
  and that `-Xkotlinc-native-runtime`, alone or naming the quirk, reproduces it.
- The shared programs in `tests/box_regressions/` assert the JVM's behaviour. A program that meets a
  platform behavior names the keys it needs on a `// JVM_PLATFORM_BEHAVIOR:` line, and each lane
  compiles it with them. Each Native and Wasm lane also builds every owned program with its own
  kotlinc and requires the same answer, reproducing kotlinc as `-Xkotlinc-compatible` does. A program that names a key is the exception: kotlinc has no
  such key, so the e2e table answers for kotlinc's side of it instead.
- A program that is about one platform's own behaviour, and not about a difference from the JVM, is
  `PLATFORM-SPECIFIC` and says why.
