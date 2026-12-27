//! Virtual calls through fake overrides that merge unrelated sibling supertype declarations select
//! the overridden declaration whose owner appears first in JVM supertype preorder.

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
fn sibling_fake_override_call_descriptors_match_kotlinc() {
    assert_module_matches_kotlinc(
        &[
            (
                "Decl.kt",
                "interface CrossIA {\n\
                 \x20   fun foo(): Any\n\
                 }\n\
                 \n\
                 interface CrossIB {\n\
                 \x20   fun foo(): CharSequence\n\
                 }\n\
                 \n\
                 interface CrossIC : CrossIA, CrossIB\n\
                 \n\
                 class CrossD : CrossIC {\n\
                 \x20   override fun foo(): String = \"OK\"\n\
                 }\n",
            ),
            (
                "Use.kt",
                "interface IA {\n\
                 \x20   fun foo(): Any\n\
                 }\n\
                 \n\
                 interface IB {\n\
                 \x20   fun foo(): CharSequence\n\
                 }\n\
                 \n\
                 interface IC1 : IA, IB\n\
                 interface IC2 : IB, IA\n\
                 interface IA2 : IA\n\
                 interface IB2 : IB\n\
                 interface IC3 : IA2, IB2\n\
                 \n\
                 open class BaseC {\n\
                 \x20   open fun foo(): CharSequence = \"OK\"\n\
                 }\n\
                 \n\
                 class Sub1 : IA, BaseC()\n\
                 \n\
                 abstract class AbsSub : IA, IB\n\
                 \n\
                 class AbsImpl : AbsSub() {\n\
                 \x20   override fun foo(): String = \"OK\"\n\
                 }\n\
                 \n\
                 interface GA<T> {\n\
                 \x20   fun f(x: T): Any\n\
                 }\n\
                 \n\
                 interface GB {\n\
                 \x20   fun f(x: String): CharSequence\n\
                 }\n\
                 \n\
                 interface GC : GA<String>, GB\n\
                 \n\
                 interface Wide {\n\
                 \x20   fun make(): CharSequence\n\
                 }\n\
                 \n\
                 interface Narrow {\n\
                 \x20   fun make(): String\n\
                 }\n\
                 \n\
                 abstract class Pick : Wide, Narrow {\n\
                 \x20   fun length(): Int = make().length\n\
                 \x20   fun wide(): CharSequence = make()\n\
                 }\n\
                 \n\
                 class Word(private val w: String) : Pick() {\n\
                 \x20   override fun make(): String = w\n\
                 }\n\
                 \n\
                 interface D1 {\n\
                 \x20   fun num(): Any\n\
                 }\n\
                 \n\
                 interface D2 {\n\
                 \x20   fun num(): Number\n\
                 }\n\
                 \n\
                 interface F3 : D1, D2\n\
                 \n\
                 class F3Impl : F3 {\n\
                 \x20   override fun num(): Int = 42\n\
                 }\n\
                 \n\
                 class Impl : IC1, IC2, IC3, GC {\n\
                 \x20   override fun foo(): String = \"OK\"\n\
                 \x20   override fun f(x: String): String = x\n\
                 }\n\
                 \n\
                 fun use(c1: IC1, c2: IC2, c3: IC3, s1: Sub1, ab: AbsSub, gc: GC, cc: CrossIC, p: Pick, f3: F3): String {\n\
                 \x20   val a: CharSequence = c1.foo()\n\
                 \x20   val b: CharSequence = c2.foo()\n\
                 \x20   val c: CharSequence = c3.foo()\n\
                 \x20   val e: CharSequence = s1.foo()\n\
                 \x20   val f: CharSequence = ab.foo()\n\
                 \x20   val g: CharSequence = gc.f(\"OK\")\n\
                 \x20   val h: CharSequence = cc.foo()\n\
                 \x20   val n = f3.num() as Int\n\
                 \x20   if (a != \"OK\" || b != \"OK\" || c != \"OK\" || e != \"OK\" || f != \"OK\" || g != \"OK\" || h != \"OK\" ||\n\
                 \x20       p.length() != 2 || p.wide() != \"OK\" || n != 42 || f3.num() !is Int) {\n\
                 \x20       return \"FAIL\"\n\
                 \x20   }\n\
                 \x20   return \"OK\"\n\
                 }\n\
                 \n\
                 fun box(): String {\n\
                 \x20   val impl = Impl()\n\
                 \x20   return use(impl, impl, impl, Sub1(), AbsImpl(), impl, CrossD(), Word(\"OK\"), F3Impl())\n\
                 }\n",
            ),
        ],
        "UseKt",
    );
}
