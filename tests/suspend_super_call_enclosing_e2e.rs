//! A `super` call to a `suspend` member on an ENCLOSING instance (`super<Base>@Outer.f()` from a
//! nested body) reaches the outer instance through a generated nonvirtual accessor on the outer
//! class. The accessor is itself a suspension point: it takes the continuation and passes it to
//! the member, as kotlinc's does. A super call on the current
//! instance is covered by `suspend_super_calls_e2e.rs`.

use super::common;

/// The classes of the shared program are kotlinc's: the calls from an inner class and an object
/// expression, to generic, value-class, interface and `Unit` members, and the accessors they reach.
/// `Base`, which makes no super call, is left out: with these members krusty interns one of its
/// names later in the constant pool than kotlinc does.
#[test]
fn an_enclosing_suspend_super_call_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "superSuspendCallFromNestedBody",
        include_str!("box_regressions/superSuspendCallFromNestedBody.kt"),
        &[
            "Base$join$1",
            "Base$label$1",
            "Base$mark$1",
            "Base$same$1",
            "Named",
            "Named$DefaultImpls",
            "Named$name$1",
            "Outer",
            "Outer$Inner",
            "Outer$Inner$run$1",
            "Outer$anonymous$nested$1",
            "Text",
            "SuperSuspendCallFromNestedBodyKt",
        ],
    );
}

/// A `super` call to an ORDINARY member is untouched: the refusal keys on the TARGET being suspend,
/// not on the dispatch being non-virtual.
#[test]
fn a_super_call_to_an_ordinary_member_still_runs() {
    assert_eq!(
        common::compile_and_run_box(
            "abstract class A {\n\
             \x20   open fun f(): String = \"O\"\n\
             }\n\
             \n\
             class B : A() {\n\
             \x20   override fun f(): String = super.f() + \"K\"\n\
             }\n\
             \n\
             fun box(): String = B().f()\n",
            "SuperOrdinaryMember",
            &[common::stdlib_jar()],
            Some(common::jdk_modules().as_path()),
        )
        .as_deref(),
        Some("OK"),
    );
}

/// …and an ordinary VIRTUAL suspend call is untouched too.
#[test]
fn a_virtual_suspend_call_still_runs() {
    assert_eq!(
        common::compile_and_run_box(
            "import kotlin.coroutines.*\n\
             import kotlin.coroutines.intrinsics.*\n\
             \n\
             abstract class A {\n\
             \x20   open suspend fun f(): String = \"O\"\n\
             }\n\
             \n\
             class B : A() {\n\
             \x20   override suspend fun f(): String = \"OK\"\n\
             }\n\
             \n\
             fun builder(c: suspend () -> String): String {\n\
             \x20   var result = \"\"\n\
             \x20   c.startCoroutine(object : Continuation<String> {\n\
             \x20       override val context = EmptyCoroutineContext\n\
             \x20       override fun resumeWith(value: Result<String>) {\n\
             \x20           result = value.getOrThrow()\n\
             \x20       }\n\
             \x20   })\n\
             \x20   return result\n\
             }\n\
             \n\
             fun box(): String = builder { (B() as A).f() }\n",
            "VirtualSuspendCall",
            &[common::stdlib_jar()],
            Some(common::jdk_modules().as_path()),
        )
        .as_deref(),
        Some("OK"),
    );
}
