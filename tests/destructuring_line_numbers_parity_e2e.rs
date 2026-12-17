//! Bytecode parity against kotlinc for per-entry `LineNumberTable` marks in destructuring
//! declarations (name-based full/short/renamed/ignored entries, positional statements, `withIndex`
//! loops, and member-extension `componentN` lambda parameters).

use super::common;

fn name_based_settings() -> krusty::language_settings::LanguageSettings {
    common::lane_language_settings(
        krusty::language_version::LanguageVersion::default(),
        &[
            krusty::features::FeatureSetting {
                feature: "NameBasedDestructuring".to_string(),
                enabled: true,
            },
            krusty::features::FeatureSetting {
                feature: "EnableNameBasedDestructuringShortForm".to_string(),
                enabled: true,
            },
        ],
    )
}

#[test]
fn name_based_destructuring_lambda_and_loop_entries_match_kotlinc_bytes() {
    const SRC: &str = r#"data class EntryPair(val first: String, val second: Int)

fun applyPair(f: (EntryPair) -> String) = f(EntryPair("OK", 1))

fun lambdaEntries(): String {
    val full = applyPair {
        (
            val first,
            val second
        ) ->
        "$first:$second"
    }
    val splitRenamed = applyPair {
        (
            val
            x
            =
            first,
            val _ = second
        ) ->
        x
    }
    val shortForm = applyPair {
        (
            first,
            second
        ) ->
        "$first$second"
    }
    val mapped = listOf(EntryPair("a", 1)).map { (val first, val second) ->
        "$first=$second"
    }
    return full + splitRenamed + shortForm + mapped.joinToString()
}

fun statementAndWithIndex(items: List<EntryPair>): Int {
    (
        val first,
        val second
    ) = items[0]
    var sum = first.length + second
    for ((val i = index, val item = value) in items.withIndex()) {
        sum += i + item.second
    }
    return sum
}
"#;
    let settings = name_based_settings();
    let classes = common::classes_against_kotlinc_module_with_settings(
        &[("NameBasedDestructuringLines.kt", SRC)],
        &settings,
    );
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn positional_destructuring_lines_and_member_ext_lambda_components_match_kotlinc_bytes() {
    const SRC: &str = r#"class Boxed(val x: String, val y: String, val z: Int)

fun makeBoxed() = Boxed("O", "K", 3)

fun runBoxed(b: Boxed, f: (Boxed) -> String) = f(b)

operator fun Boxed.component1() = x

object ComponentHost {
    operator fun Boxed.component2() = y
}

fun ComponentHost.positionalLambdaWithMemberExtension(b: Boxed): String {
    operator fun Boxed.component3() = z
    return runBoxed(b) { (
        a,
        bVal,
        c
    ) ->
        "$a$bVal$c"
    }
}

fun ComponentHost.splitPositionalStatements(): String {
    val (
        x,
        y
    ) = makeBoxed()
    val (a, b) =
        makeBoxed()
    return "$x$y$a$b"
}

fun positionalWithIndex(items: List<Boxed>): Int {
    var total = 0
    for ((i, elem) in items.withIndex()) {
        total += i + elem.z
    }
    return total
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("PositionalDestructuringLines.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
