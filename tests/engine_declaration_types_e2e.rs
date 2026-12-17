//! Declaration types the signature WALK cannot compute, answered by the resolution engine.
//!
//! Each shape here reached emission with a resolution answer in place of a type before the engine
//! was asked: `Ty::Error` or the not-determined marker, both of which erase to `java/lang/Object`
//! in a descriptor and to `<error>` in `@Metadata`. A wrong descriptor is not a diagnostic — it is
//! a class that loads and then throws — so every case runs on a real JVM rather than only checking.

use super::common;

/// A delegated property whose `getValue` is a module-level EXTENSION with an inferred return.
///
/// The read goes through a receiver, so it arrives at the member seam, but the declaration is
/// top-level and no owner chain contains it. Undetermined, the property's own type stayed a marker
/// and reached a JVM descriptor, where it was not a type at all.
///
/// Checked rather than RUN: lowering a top-level delegated property to a module-level `getValue`
/// is a separate, pre-existing gap (the whole `delegatedProperty/delegateToFinalProperty` corpus
/// family fails the same way on master). What this fixes is the property's TYPE, so that is what
/// is asserted.
#[test]
fn delegate_get_value_is_a_module_extension_with_an_inferred_return() {
    common::expect_front_end_ok_files_with_stdlib(
        &["class Source { val value = 1 }\n\
           val source = Source()\n\
           operator fun Int.getValue(thisRef: Any?, property: Any?) =\n\
           \x20 if (this == 1) \"OK\" else \"FAIL\"\n\
           val delegated by source.value\n\
           fun use(): Int = delegated.length\n"],
        "engine-delegate-module-extension",
    );
}

/// An OVERLOADED member spelling with an inferred return.
///
/// A demand that arrives with a name alone cannot choose between overloads, so the by-spelling
/// index drops them — and dropping them from the PUBLISH pass too left both settling to `Unit`.
/// The consequence was argument-order dependence: the same two files compiled in one order and
/// reported "return type mismatch: expected 'String', actual 'Unit'" in the other.
#[test]
fn overloaded_member_returns_do_not_depend_on_file_order() {
    let user = "fun box(): String = Holder().pick()\n";
    let declaration = "class Holder { fun pick() = \"OK\"; fun pick(n: Int) = n }\n";
    common::expect_front_end_ok_files_with_stdlib(
        &[user, declaration],
        "engine-overload-user-first",
    );
    common::expect_front_end_ok_files_with_stdlib(
        &[declaration, user],
        "engine-overload-declaration-first",
    );
}

/// A member EXTENSION whose receiver is a TYPE PARAMETER, returning an anonymous object.
///
/// `check_method` reads `scope.this_ty()` before pushing the extension receiver, to decide which
/// table the inferred return belongs in. Handed a scope whose `this` was already the extension
/// receiver, that read a type parameter rather than the declaring class, so the return was recorded
/// in NEITHER table and the declaration settled to `Unit` — every member reached through it was
/// then an unresolved reference.
#[test]
fn a_generic_member_extension_returning_an_anonymous_object() {
    common::expect_box_ok_with_stdlib(
        "class Wrapper {\n\
         \x20 private fun <T : Any> T.boxed() = object {\n\
         \x20 \x20 fun unwrap(): T = this@boxed\n\
         \x20 }\n\
         \x20 fun run(): Int = 1.boxed().unwrap() + 1\n\
         }\n\
         fun box(): String = if (Wrapper().run() == 2) \"OK\" else \"FAIL\"\n",
        "engine-generic-member-extension-anon",
    );
}

/// A CHAIN of anonymous objects, each member returning the next.
///
/// An anonymous object's member was the one declaration kept on the walk's answer, on the reasoning
/// that nothing could look it up. It can: its class is a source declaration like any other. And the
/// walk cannot answer it at all when the body constructs another anonymous object, because the
/// registry naming those types is still being built while the walk runs — so the member typed as an
/// error, and every member reached through it was unresolved.
#[test]
fn a_chain_of_anonymous_object_members() {
    common::expect_box_ok_with_stdlib(
        "object Chain {\n\
         \x20 private val first = object {\n\
         \x20 \x20 fun second() = object {\n\
         \x20 \x20 \x20 fun third() = object {\n\
         \x20 \x20 \x20 \x20 fun value() = \"OK\"\n\
         \x20 \x20 \x20 }\n\
         \x20 \x20 }\n\
         \x20 }\n\
         \x20 private val second = first.second()\n\
         \x20 val value = second.third().value()\n\
         }\n\
         fun box(): String = Chain.value\n",
        "engine-anonymous-object-chain",
    );
}

/// A not-determined operand is never a type mismatch.
///
/// While a declaration's own type is being resolved, an expression that reads it carries the
/// marker. Comparing that against anything and reporting the difference names `<not determined>` —
/// a placeholder the source never wrote — for a program that is fine. Whatever could not be
/// determined is reported at its own declaration, once.
#[test]
fn a_not_determined_operand_is_not_a_mismatch() {
    common::expect_front_end_ok_files_with_stdlib(
        &["class Holder {\n\
           \x20 val width = compute()\n\
           \x20 val doubled: Int = width * 2\n\
           \x20 fun compute() = 21\n\
           }\n\
           fun use(): Int = Holder().doubled\n"],
        "engine-marker-is-not-a-mismatch",
    );
}

/// A not-determined argument makes a call UNANSWERED, not ambiguous.
///
/// Every overload accepts a marker, so reporting the ambiguity describes the missing answer rather
/// than the program — `append(x)` on a `StringBuilder` listed a dozen candidates where the only
/// fact was that `x`'s declaration had not been resolved yet.
#[test]
fn a_not_determined_argument_is_not_an_ambiguity() {
    common::expect_front_end_ok_files_with_stdlib(
        &["class Holder {\n\
           \x20 val width = compute()\n\
           \x20 fun render(): String = StringBuilder().append(width).toString()\n\
           \x20 fun compute() = 21\n\
           }\n\
           fun use(): String = Holder().render()\n"],
        "engine-marker-is-not-an-ambiguity",
    );
}
