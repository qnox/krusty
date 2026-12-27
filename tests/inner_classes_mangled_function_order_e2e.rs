//! `kotlinc` sorts `InnerClasses` rows by `IrClass.fqNameWhenAvailable`, which reads each
//! enclosing function's lowered IR name (value-class mangling and `$suspendImpl` included,
//! `@JvmName` and internal module suffixes excluded).

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn value_class_mangled_functions_and_continuations_match_kotlinc_inner_classes_order() {
    assert_module_matches_kotlinc(&[(
        "MangledOrder.kt",
        "package order\n\
         \n\
         @JvmInline value class BoxAny(val v: Any?)\n\
         @JvmInline value class BoxInt(val v: Int)\n\
         @JvmInline value class BoxLong(val v: Long)\n\
         \n\
         suspend fun pause(): Int = 1\n\
         \n\
         fun BoxAny.obj(): Any = object {}\n\
         fun BoxInt.obj(): Any = object {}\n\
         fun BoxLong.obj(): Any = object {}\n\
         \n\
         suspend fun BoxAny.ext(): Int {\n\
         \x20   val x = pause()\n\
         \x20   return x + 1\n\
         }\n\
         suspend fun BoxInt.ext(): Int {\n\
         \x20   val x = pause()\n\
         \x20   return x + 1\n\
         }\n\
         suspend fun BoxLong.ext(): Int {\n\
         \x20   val x = pause()\n\
         \x20   return x + 1\n\
         }\n\
         \n\
         @JvmInline\n\
         value class Host(val v: Int) {\n\
         \x20   fun m(a: BoxAny): Any = object {}\n\
         \x20   fun m(a: BoxInt): Any = object {}\n\
         \x20   fun m(): Any = object {}\n\
         }\n",
    )]);
}

#[test]
fn open_suspend_jvm_name_internal_and_defaulted_lambdas_match_kotlinc_inner_classes_order() {
    assert_module_matches_kotlinc(&[(
        "SuspendAndDefaultsOrder.kt",
        "package order\n\
         \n\
         @JvmInline value class BoxInt(val v: Int)\n\
         \n\
         suspend fun pause(): Int = 1\n\
         \n\
         open class Base {\n\
         \x20   open suspend fun f(a: BoxInt): Int {\n\
         \x20       val x = pause()\n\
         \x20       return x + 1\n\
         \x20   }\n\
         \x20   open suspend fun f(): Int {\n\
         \x20       val x = pause()\n\
         \x20       return x + 1\n\
         \x20   }\n\
         \x20   open suspend fun o(a: BoxInt): Any = object {}\n\
         \x20   open suspend fun o(): Any = object {}\n\
         }\n\
         \n\
         @JvmName(\"aaaNamed\")\n\
         fun zzzSource(): Any = object {}\n\
         fun mmmSource(): Any = object {}\n\
         \n\
         @JvmName(\"aaaSusp\")\n\
         suspend fun zzzSusp(): Int {\n\
         \x20   val x = pause()\n\
         \x20   return x + 1\n\
         }\n\
         suspend fun mmmSusp(): Int {\n\
         \x20   val x = pause()\n\
         \x20   return x + 1\n\
         }\n\
         \n\
         class VisibilityOrder {\n\
         \x20   fun b1(x: Int): Any = object {}\n\
         \x20   internal fun b1(): Any = object {}\n\
         }\n\
         \n\
         inline fun wrapped(noinline f: () -> String = { \"OK\" }): String = { f() }.let { it() }\n",
    )]);
}
