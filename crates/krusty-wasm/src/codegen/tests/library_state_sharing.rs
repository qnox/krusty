//! What a program compiles to does not depend on which programs were compiled over the same
//! libraries before it.
//!
//! Compilations over one library set share the external identities, lookups and memos they derive
//! from it. An identity is a number given to a declaration when some program first touches it, so
//! two histories number the same declarations differently; the emitted bytes must not follow.

use super::*;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::libraries::SemanticPlatform;
use krusty::symbol_source::{SymbolNamespace, SymbolSource};

/// Each program reaches library bodies the others do not: collections, sequences and the
/// coroutine machinery under them, strings, maps and sorting, ranges and arrays.
const PROGRAMS: [&str; 7] = [
    r#"
fun box(): String {
    val numbers = listOf(3, 1, 4, 1, 5, 9, 2, 6)
    val total = numbers.filter { it > 1 }.map { it * 2 }.sum()
    return if (total == 58 && numbers.distinct().size == 7) "OK" else "fail $total"
}
"#,
    r#"
fun box(): String {
    val squares = sequence {
        var n = 1
        while (true) { yield(n * n); n++ }
    }.take(5).toList()
    val evens = generateSequence(2) { it + 2 }.takeWhile { it < 11 }.toList()
    return if (squares == listOf(1, 4, 9, 16, 25) && evens.size == 5) "OK" else "fail $squares $evens"
}
"#,
    r#"
fun box(): String {
    val text = buildString {
        append("kotlin")
        append('-')
        append("wasm".uppercase())
    }
    val parts = "a,b,,c".split(",")
    val joined = parts.joinToString("|")
    return if (text == "kotlin-WASM" && joined == "a|b||c" && "7".padStart(3, '0') == "007") "OK" else "fail $text $joined"
}
"#,
    r#"
fun box(): String {
    val map = mutableMapOf<String, Int>()
    for (word in "the quick brown fox jumps over the lazy dog the end".split(" ")) {
        map[word] = (map[word] ?: 0) + 1
    }
    val ordered = map.entries.sortedWith(compareBy({ -it.value }, { it.key })).map { it.key }
    val groups = listOf("aa", "b", "cc", "d").groupBy { it.length }
    return if (ordered.first() == "the" && groups[2]?.size == 2 && groups[1]?.size == 2) "OK" else "fail $ordered $groups"
}
"#,
    r#"
fun box(): String {
    var sum = 0
    for (i in 10 downTo 1 step 3) sum += i
    val array = IntArray(5) { it * it }
    val reversed = array.reversed()
    val builder = StringBuilder()
    for (value in reversed) builder.append(value).append(' ')
    return if (sum == 22 && builder.toString().trim() == "16 9 4 1 0") "OK" else "fail $sum $builder"
}
"#,
    r#"
import kotlin.coroutines.*

fun box(): String {
    var result = "fail"
    val continuation = Continuation<String>(EmptyCoroutineContext) { result = it.getOrThrow() }
    suspend fun produce(): String = suspendCoroutine { it.resume("OK") }
    val start: suspend () -> String = { produce() }
    start.startCoroutine(continuation)
    return result
}
"#,
    r#"
fun box(): String {
    if (0.0f.toBits() == (-0.0f).toBits()) return "fail1"
    val n1 = Float.fromBits(0x7fc0_0001)
    val r1 = Float.fromBits(n1.toBits())
    if (!r1.isNaN() || Double.fromBits(1.0.toBits()) != 1.0) return "fail2"
    return "OK"
}
"#,
];

fn stdlib(target: WasmTarget) -> KlibLibraries {
    let path = krusty::toolchain::kotlin_stdlib_klib_or_reason(
        krusty::backend::Backend::compilation_target(&WasmBackend::new(target)),
    )
    .unwrap_or_else(|reason| panic!("the exact target stdlib must be provisioned: {reason}"));
    KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
        path,
        KlibStdlibSemantics::Wasm,
    )])
    .unwrap()
}

/// What the program compiles to, whole: every artifact's name and bytes.
fn emitted(target: WasmTarget, libraries: &KlibLibraries, source: &str) -> Vec<(String, Vec<u8>)> {
    let provider: Box<dyn SemanticPlatform> = Box::new(libraries.for_compilation());
    let (artifacts, diagnostics) =
        compile_program_with_provider(target, Entry::Box, &[source], provider);
    assert_eq!(diagnostics, Vec::<String>::new(), "{source}");
    assert!(!artifacts.is_empty());
    artifacts
}

/// The number `libraries` gave `kotlin.collections.listOf(vararg)` and its other overloads.
fn numbering_of_list_of(libraries: &KlibLibraries) -> Vec<u32> {
    let package = SymbolNamespace::Package(krusty::types::type_name("kotlin/collections"));
    let symbols = libraries.symbols(package, "listOf");
    symbols
        .callables
        .functions()
        .iter()
        .map(|function| {
            function
                .callable
                .external_identity
                .expect("a KLIB function carries an external identity")
                .raw()
        })
        .collect()
}

#[test]
fn what_a_program_compiles_to_does_not_depend_on_the_programs_compiled_before_it() {
    for target in WasmTarget::ALL {
        let base = stdlib(target);
        let forward = base.with_isolated_derived_state();
        let backward = base.with_isolated_derived_state();

        let forward_bytes = PROGRAMS
            .iter()
            .map(|source| emitted(target, &forward, source))
            .collect::<Vec<_>>();
        let mut backward_bytes = PROGRAMS
            .iter()
            .rev()
            .map(|source| emitted(target, &backward, source))
            .collect::<Vec<_>>();
        backward_bytes.reverse();

        // The two histories must number the same declaration differently, or they prove nothing.
        assert_ne!(
            numbering_of_list_of(&forward),
            numbering_of_list_of(&backward),
            "{target:?}: the two orders numbered `listOf` alike"
        );

        for (index, source) in PROGRAMS.iter().enumerate() {
            assert!(
                forward_bytes[index] == backward_bytes[index],
                "{target:?}: program {index} compiled differently after other programs ran"
            );
            // A program on a table of its own is what the box lane produced before sharing.
            let alone = emitted(target, &base.with_isolated_derived_state(), source);
            assert!(
                alone == forward_bytes[index],
                "{target:?}: program {index} differs from its compile on a table of its own"
            );
        }
    }
}
