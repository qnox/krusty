//! Delegated member bridges follow kotlinc's `irClass.declarations` order:
//! source-declared members first, then compiler-generated non-delegation members (such as data
//! class `componentN`), then inherited superclass implementations, and finally interface
//! delegation forwarders in member declaration order.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)], main_class: &str) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    let reference = common::kotlinc_box_files_result(sources, main_class);
    assert_eq!(reference, "OK", "kotlinc runs the fixture");
    let krusty = common::compile_and_run_files_with_stdlib(sources).expect("krusty runs fixture");
    assert_eq!(krusty, reference);
}

#[test]
fn delegated_member_bridges_match_kotlinc_order() {
    assert_module_matches_kotlinc(
        &[(
            "Main.kt",
            "interface A<T> {\n\
             \x20   var p: T\n\
             \x20   fun f(): T\n\
             }\n\
             \n\
             class BaseA<T>(override var p: T) : A<T> {\n\
             \x20   override fun f(): T = p\n\
             }\n\
             \n\
             interface B<T> {\n\
             \x20   fun g(): T\n\
             \x20   val q: T\n\
             }\n\
             \n\
             class BaseB<T>(override val q: T) : B<T> {\n\
             \x20   override fun g(): T = q\n\
             }\n\
             \n\
             interface IS<T> {\n\
             \x20   fun s(): T\n\
             }\n\
             \n\
             open class Super {\n\
             \x20   open fun s(): String = \"s\"\n\
             }\n\
             \n\
             interface IComp<T> {\n\
             \x20   operator fun component1(): T\n\
             }\n\
             \n\
             interface ExtA<T> {\n\
             \x20   var String.ep: T\n\
             \x20   fun String.ef(): T\n\
             }\n\
             \n\
             class BaseExtA<T>(var v: T) : ExtA<T> {\n\
             \x20   override var String.ep: T\n\
             \x20       get() = v\n\
             \x20       set(value) { v = value }\n\
             \x20   override fun String.ef(): T = v\n\
             }\n\
             \n\
             class X : A<String?> by BaseA(null)\n\
             \n\
             class OwnFnThenProp : B<String>, A<String?> by BaseA(null) {\n\
             \x20   override fun g(): String = \"g\"\n\
             \x20   override val q: String get() = \"q\"\n\
             }\n\
             \n\
             class OwnPropThenFn : B<String>, A<String?> by BaseA(null) {\n\
             \x20   override val q: String get() = \"q\"\n\
             \x20   override fun g(): String = \"g\"\n\
             }\n\
             \n\
             class MultiAB : A<String?> by BaseA(\"a\"), B<String?> by BaseB(\"b\")\n\
             class MultiBA : B<String?> by BaseB(\"b\"), A<String?> by BaseA(\"a\")\n\
             \n\
             class WithSuper : Super(), IS<String>, A<String?> by BaseA(null)\n\
             \n\
             data class DataWithSuper(val x: String) : Super(), IS<String>, IComp<String>\n\
             \n\
             class WithMemberExt : ExtA<String?> by BaseExtA(\"ext\")\n\
             \n\
             fun box(): String {\n\
             \x20   val x = X()\n\
             \x20   (x as A<Any?>).p = \"ok\"\n\
             \x20   if ((x as A<Any?>).f() != \"ok\") return \"fail X\"\n\
             \x20   if ((OwnFnThenProp() as B<Any?>).g() != \"g\") return \"fail OwnFnThenProp\"\n\
             \x20   if ((OwnPropThenFn() as B<Any?>).q != \"q\") return \"fail OwnPropThenFn\"\n\
             \x20   if ((MultiAB() as A<Any?>).f() != \"a\" || (MultiBA() as B<Any?>).g() != \"b\") return \"fail Multi\"\n\
             \x20   val ws = WithSuper()\n\
             \x20   if ((ws as IS<Any?>).s() != \"s\") return \"fail Super\"\n\
             \x20   val cd = DataWithSuper(\"d\")\n\
             \x20   if ((cd as IComp<Any?>).component1() != \"d\" || (cd as IS<Any?>).s() != \"s\") return \"fail Data\"\n\
             \x20   val wme = WithMemberExt()\n\
             \x20   with(wme as ExtA<Any?>) {\n\
             \x20       \"k\".ep = \"ok2\"\n\
             \x20       if (\"k\".ef() != \"ok2\") return \"fail Ext\"\n\
             \x20   }\n\
             \x20   return \"OK\"\n\
             }\n",
        )],
        "MainKt",
    );
}
