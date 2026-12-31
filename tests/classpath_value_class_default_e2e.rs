//! Value-class parameters COMBINED with defaults / copy / suspend on classpath types — each mangles the
//! JVM name AND involves a synthetic overload:
//!   g1  ctor: value-class param + omitted defaulted param  — `Rec(id = id)` (`Rec(id: Vid, n: Int = 0)`)
//!   f2  `.copy()` on a data class with a value-class param  — `c.copy(name = "b")` (mangled `copy-<h>$default`)
//!   f4  suspend interface method with a value-class param    — `p.get(id)` (`get-<h>(String, Continuation)`)
//! Library compiled by kotlinc (the real mangled/synthetic ABI); consumed by krusty.
//! Needs the JVM toolchain + kotlin-stdlib; skips otherwise.
use super::common;

const LIB: &str = "package lib\n\
     @JvmInline value class Vid(val v: String)\n\
     class Rec(val id: Vid, val n: Int = 0)\n\
     data class Cat(val id: Vid, val name: String)\n\
     interface Port { suspend fun get(id: Vid): String }\n\
     private class PortImpl : Port { override suspend fun get(id: Vid): String = \"cat-\" + id.v }\n\
     fun makePort(): Port = PortImpl()\n";

#[test]
fn value_class_ctor_default_and_data_copy() {
    let jdk = common::jdk_modules();
    let sl = common::stdlib_jar();
    let Some(libout) = common::compile_lib("vcdef", LIB) else {
        return;
    };
    let cp = vec![libout.clone(), sl.clone()];
    // g1: `Rec(id = id)` — value-class param supplied, defaulted `n` omitted (→ synthetic default ctor).
    // f2: `c.copy(name = "b")` — value-class param `id` omitted, filled from receiver (mangled copy$default).
    let main = "import lib.Rec\n\
        import lib.Vid\n\
        import lib.Cat\n\
        fun box(): String {\n\
        \x20 val r = Rec(id = Vid(\"x\"))\n\
        \x20 if (r.id.v != \"x\" || r.n != 0) return \"fail g1: ${r.id.v},${r.n}\"\n\
        \x20 val r2 = Rec(id = Vid(\"y\"), n = 3)\n\
        \x20 if (r2.n != 3) return \"fail g1b: ${r2.n}\"\n\
        \x20 val c = Cat(Vid(\"p\"), \"a\")\n\
        \x20 val c2 = c.copy(name = \"b\")\n\
        \x20 if (c2.id.v != \"p\" || c2.name != \"b\") return \"fail f2: ${c2.id.v},${c2.name}\"\n\
        \x20 val c3 = c.copy(id = Vid(\"q\"))\n\
        \x20 if (c3.id.v != \"q\" || c3.name != \"a\") return \"fail f2b: ${c3.id.v},${c3.name}\"\n\
        \x20 return \"OK\"\n\
        }\n";
    let classes = common::compile_in_process(main, "Main", &cp, Some(jdk.as_path()))
        .expect("krusty failed to compile value-class ctor-default / data-copy");
    match common::run_box(&classes, "MainKt", &[libout, sl]) {
        Some(o) => assert_eq!(o.trim(), "OK", "box() = {o:?}"),
        None => eprintln!("skipping: box runner unavailable"),
    }
}

#[test]
fn suspend_value_class_param_member_resolves_and_emits_cps() {
    // f4: a suspend interface method with a value-class parameter (`get-<hash>(String, Continuation)`).
    // Running needs a coroutine driver; assert instead that it COMPILES (resolution was the bug) and emits
    // the mangled CPS call with the unboxed value-class argument — the exact shape kotlinc produces.
    let jdk = common::jdk_modules();
    let sl = common::stdlib_jar();
    let Some(libout) = common::compile_lib("vcsusp", LIB) else {
        return;
    };
    let cp = vec![libout.clone(), sl.clone()];
    let main = "import lib.Port\n\
        import lib.Vid\n\
        suspend fun use(p: Port): String = p.get(Vid(\"7\"))\n\
        fun box(): String = \"OK\"\n";
    let classes = common::compile_in_process(main, "Main", &cp, Some(jdk.as_path()))
        .expect("krusty failed to compile suspend value-class-param member call");
    // The `use` facade method must call the mangled CPS member on the interface with the unboxed value.
    let facade = classes
        .iter()
        .find(|(n, _)| n.ends_with("MainKt"))
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .expect("MainKt facade emitted");
    assert!(
        facade.contains("get-") && facade.contains("Continuation"),
        "expected a mangled CPS call `get-<hash>(…Continuation…)` in the emitted facade"
    );
    assert!(
        facade.contains("constructor-impl"),
        "expected the value-class argument unboxed via constructor-impl"
    );
}

#[test]
fn suspend_value_class_default_call_in_a_lambda_inserts_continuation_before_masks() {
    let library = r#"
        package lib

        @JvmInline
        value class Token(val value: String)

        suspend fun read(token: Token = Token("OK")): String = token.value
    "#;
    let main = r#"
        import kotlin.coroutines.*
        import lib.read

        fun runImmediate(block: suspend () -> String): String {
            var outcome = "not completed"
            block.startCoroutine(Continuation(EmptyCoroutineContext) {
                outcome = it.getOrThrow()
            })
            return outcome
        }

        fun box(): String = runImmediate { read() }
    "#;

    let Some(output) = common::expect_box_run_against(
        "suspend_value_class_default_continuation_slot",
        library,
        main,
    ) else {
        eprintln!("skipping: kotlinc/JVM toolchain unavailable");
        return;
    };
    assert_eq!(output.trim(), "OK", "box() returned {output:?}");
}

/// Comparing a dependency value class's construction that omits a defaulted argument calls
/// `equals-impl0` on both carriers, as comparing its plain construction does, with no null guard or
/// temporary. The program's facade class must be kotlinc's.
#[test]
fn dependency_default_construction_compares_with_equals_impl0() {
    const LIB: &str = "package lib\n\
         @JvmInline value class Id(val raw: Int)\n\
         @JvmInline value class Level(val id: Id = Id(9))\n";
    const MAIN: &str = "import lib.Id\n\
         import lib.Level\n\
         fun box(): String {\n\
         \x20   if (Level() != Level(Id(9))) return \"default\"\n\
         \x20   if (Level(Id(2)) == Level()) return \"supplied\"\n\
         \x20   return \"OK\"\n\
         }\n";
    let Some(classes) = common::classes_against_kotlinc_lib("Main", &[("Lib.kt", LIB)], MAIN)
    else {
        return;
    };
    let main = |classes: &std::collections::BTreeMap<String, Vec<u8>>| {
        classes
            .get("MainKt")
            .expect("the program's facade class")
            .clone()
    };
    assert_eq!(main(&classes.krusty), main(&classes.reference));
}

/// kotlinc's `$default` constructor takes a defaulted value class over a nullable type as its box,
/// while the constructor itself takes the carrier. A call that omits an argument goes to the former,
/// with a supplied one boxed, and the program's facade class is kotlinc's.
#[test]
fn dependency_default_constructor_takes_a_nullable_carrier_value_class_boxed() {
    const LIB: &str = "package lib\n\
         @JvmInline value class Id(val v: String?)\n\
         class Rec(val id: Id = Id(\"a\"), val n: Int = 0) {\n\
         \x20   val a: Int\n\
         \x20   constructor(a: Int, id: Id = Id(\"q\"), n: Int = 1) : this(id, n + a)\n\
         \x20   init { a = 0 }\n\
         }\n";
    const MAIN: &str = "import lib.Id\n\
         import lib.Rec\n\
         fun box(): String {\n\
         \x20   if (Rec().id.v != \"a\") return \"omitted\"\n\
         \x20   if (Rec(Id(\"w\")).id.v != \"w\") return \"supplied\"\n\
         \x20   if (Rec(n = 3).n != 3) return \"later\"\n\
         \x20   if (Rec(a = 2).id.v != \"q\") return \"secondary\"\n\
         \x20   if (Rec(a = 2, id = Id(\"z\")).id.v != \"z\") return \"secondary supplied\"\n\
         \x20   return \"OK\"\n\
         }\n";
    let Some(output) = common::expect_box_run_against("dependency_boxed_ctor_default", LIB, MAIN)
    else {
        eprintln!("skipping: kotlinc/JVM toolchain unavailable");
        return;
    };
    assert_eq!(output.trim(), "OK", "box() returned {output:?}");
    let Some(classes) = common::classes_against_kotlinc_lib("Main", &[("Lib.kt", LIB)], MAIN)
    else {
        return;
    };
    assert_eq!(
        classes.krusty.get("MainKt"),
        classes.reference.get("MainKt")
    );
}
