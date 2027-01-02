//! `LESS_VISIBLE_TYPE_IN_INLINE_ACCESSED_SIGNATURE_ERROR` and
//! `NON_PUBLIC_CALL_FROM_PUBLIC_INLINE`: an inline body in a non-public class reports exposed
//! less-visible signature types against the inline declaration's effective visibility, while a
//! public-API inline body rejects constructors and members of non-public classes and allows calls
//! to private inline declarations whose own class is internal.

use super::common;

#[test]
fn exposed_private_type_in_non_public_class_inline_matches_kotlinc() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "ExposedInline.kt",
        r#"private class C
internal class A {
    private fun privateFun(): C = C()
    inline fun internalFun() {
        privateFun()
    }
}
internal open class P {
    private fun privateFun(): C = C()
    protected inline fun protectedFun() {
        privateFun()
    }
}
internal class Collector {
    private inline fun twice(x: Int): Int = x + x
    inline fun useTwice(x: Int): Int = twice(x)
    private inline fun privOk(): C = C()
}
"#,
    )]);
}

#[test]
fn public_inline_in_package_rejects_private_class_constructor_and_member() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "NonPublicOwnerInline.kt",
        r#"private class Z public constructor() {
    public fun publicFun() {}
}

public inline fun test() {
    Z().publicFun()
}
"#,
    )]);
}

#[test]
fn public_inline_anonymous_object_rejects_internal_member_call() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "AnonymousObjectInline.kt",
        r#"abstract class C {
    internal fun foo(x: String) = x

    abstract fun bar(): String
}

inline fun baz(crossinline block: () -> String) = object : C() {
    override fun bar() = foo(block())
}
"#,
    )]);
}

#[test]
fn anonymous_object_members_inside_inline_functions_compile_like_kotlinc() {
    common::assert_accepted_like_kotlinc(
        r#"public inline fun outerPublic(x: String): String =
    object {
        private fun helper() = x
        inline fun wrap(block: () -> String) = block()
        fun run() = wrap { helper() }
    }.run()

internal class Holder {
    inline fun outerInternal(x: String): String =
        object {
            private fun helper() = x
            inline fun wrap(block: () -> String) = block()
            fun run() = wrap { helper() }
        }.run()
}
"#,
    );
}

#[test]
fn public_inline_checks_constructor_visibility_and_published_api_like_kotlinc() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "PublicInlineConstructors.kt",
        r#"class Sec {
    private constructor(x: Int)

    inline fun make() = Sec(1)
}

class Prim private constructor(x: Int) {
    inline fun make() = Prim(1)
}

class IntCtor {
    internal constructor(x: Int)

    inline fun make() = IntCtor(1)
}

class PubApi {
    @PublishedApi
    internal constructor(x: Int)

    inline fun make() = PubApi(1)
}

class ImplicitCtor {
    inline fun make() = ImplicitCtor()
}
"#,
    )]);
}
