//! A source lambda inlined into a suspend function keeps a stacked `new`/`dup` over its own inline
//! calls. kotlinc regenerates that construction after the suspension's stack was saved, so its
//! temporaries take slots above the suspension spill and the continuation.

use super::common;

#[test]
fn a_construction_stacked_over_an_inline_call_in_a_suspend_lambda_takes_slots_like_kotlinc() {
    const SRC: &str = r#"interface Source { suspend fun list(id: String): List<String> }

class Row(val id: String, val items: List<String>?, val error: String?)

object Rows {
    suspend fun load(ids: List<String>, source: Source): List<Row> =
        ids.map { id ->
            val items = source.list(id)
            Row(id, items.map { it.trim() }, null)
        }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("Rows.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_construction_stacked_over_inline_calls_in_a_plain_lambda_is_regenerated_like_kotlinc() {
    const SRC: &str = r#"class Policy(val day: String)

class Pool(val name: String)

class Config(val name: String, val policy: Policy?, val pools: List<Pool>)

class Raw(val id: String, val name: String, val policy: String?, val pools: List<String>)

object Configs {
    fun load(raws: List<Raw>): Map<String, Config> =
        raws.associate { raw ->
            raw.id to
                Config(
                    raw.name,
                    raw.policy?.let { Policy(it) },
                    raw.pools.map { Pool(it) },
                )
        }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("Configs.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
