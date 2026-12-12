//! An elvis over a safe call keeps its own null check of the safe call's value, as kotlinc's
//! output does: the selector's non-null type does not fuse the two null jumps. Only the bytecode
//! null-check analysis removes the elvis's check, where it proves the value non-null.
use super::common;

const SOURCE: &str = "package store\n\
                      \n\
                      class Box(val name: String, val n: Int) {\n\
                      \x20   fun label(): String = name\n\
                      }\n\
                      \n\
                      fun call(b: Box?): String = b?.label() ?: \"none\"\n\
                      fun property(b: Box?): String = b?.name ?: \"none\"\n\
                      fun primitive(b: Box?): Int = b?.n ?: -1\n\
                      fun early(b: Box?): String {\n\
                      \x20   val v = b?.label() ?: return \"early\"\n\
                      \x20   return v\n\
                      }\n\
                      fun chain(b: Box?, c: Box): String = b?.label() ?: c.label()\n";

#[test]
fn an_elvis_over_a_safe_call_keeps_its_null_check_like_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "ElvisOverSafeCall",
        SOURCE,
        "store/ElvisOverSafeCallKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("store/ElvisOverSafeCallKt differs from kotlinc: {diff}"));
}

#[test]
fn a_safe_call_elvis_fallback_line_starts_after_the_null_pop() {
    let source = include_str!("box_regressions/safeCallElvisFallbackLine.kt");
    let classes = common::classes_against_kotlinc_module(&[("Elvis.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_discarded_unit_safe_call_elvis_matches_kotlinc_without_leaking_unit() {
    let source = include_str!("box_regressions/discardedUnitSafeCallElvis.kt");
    let classes =
        common::classes_against_kotlinc_module(&[("DiscardedUnitSafeCallElvis.kt", source)]);
    assert_eq!(
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>(),
        "exact class inventory"
    );
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_files_with_stdlib(
        &[("DiscardedUnitSafeCallElvis.kt", source)],
        "DiscardedUnitSafeCallElvisKt",
    );
}

#[test]
fn exposed_try_catch_with_discarded_unit_safe_call_elvis_compiles_and_runs() {
    let source = "\
        class Conn(var state: String = \"\", val failClose: Boolean = false) {\n\
            var iso: Int = 0\n\
            var closed: Boolean = false\n\
            fun close() {\n\
                closed = true\n\
                if (failClose) throw IllegalStateException(\"close-boom\")\n\
            }\n\
        }\n\
        class Db(var flag: Boolean = false, var nextFailClose: Boolean = false) {\n\
            var lastConn: Conn? = null\n\
            fun connector(): Conn = Conn(failClose = nextFailClose).also { lastConn = it }\n\
        }\n\
        class Tx(\n\
            val db: Db,\n\
            val setup: ((Conn, Tx) -> Unit)?,\n\
            val outer: Conn?,\n\
        ) {\n\
            val connectionLazy = lazy(LazyThreadSafetyMode.NONE) {\n\
                outer ?: db.connector().apply {\n\
                    try {\n\
                        setup?.invoke(this, this@Tx) ?: run {\n\
                            if (db.flag) {\n\
                                iso = 1\n\
                            }\n\
                        }\n\
                    } catch (e: Exception) {\n\
                        try {\n\
                            close()\n\
                        } catch (ce: Exception) {\n\
                            e.addSuppressed(ce)\n\
                        }\n\
                        throw e\n\
                    }\n\
                }\n\
            }\n\
        }\n\
        fun box(): String {\n\
            val db = Db(flag = true)\n\
            val outer = Conn(\"outer;\")\n\
            if (Tx(db, null, outer).connectionLazy.value !== outer) return \"outer\"\n\
            val defaultConn = Tx(db, null, null).connectionLazy.value\n\
            if (defaultConn.iso != 1 || defaultConn.closed) return \"default: ${defaultConn.iso}\"\n\
            db.flag = false\n\
            val configured = Tx(db, { c, _ -> c.state += \"configured;\" }, null).connectionLazy.value\n\
            if (configured.state != \"configured;\" || configured.iso != 0) return \"configured: ${configured.state}\"\n\
            db.nextFailClose = true\n\
            val caught = try {\n\
                Tx(db, { _, _ -> throw IllegalStateException(\"setup-boom\") }, null).connectionLazy.value\n\
                return \"no-throw\"\n\
            } catch (e: IllegalStateException) {\n\
                e\n\
            }\n\
            if (caught.message != \"setup-boom\") return \"msg: ${caught.message}\"\n\
            if (caught.suppressedExceptions.singleOrNull()?.message != \"close-boom\") return \"suppressed\"\n\
            if (db.lastConn?.closed != true) return \"not-closed\"\n\
            return \"OK\"\n\
        }\n\
    ";
    common::expect_box_ok_files_with_stdlib(
        &[("ExposedTryCatchSafeCallElvis.kt", source)],
        "ExposedTryCatchSafeCallElvisKt",
    );
}
