//! A type reference written `_` that resolves to a type parameter named `_` is
//! `UNDERSCORE_USAGE_WITHOUT_BACKTICKS` where a declaration's signature mentions it. A property's
//! type, a `vararg` parameter and a function type's parts are not checked.
//! Every program goes through kotlinc and the complete reports are compared, names included.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_type_parameter_use_in_a_signature_is_named() {
    assert_matches_kotlinc(
        "open class Base<T>\n\
         class Foo<K>\n\
         class C1<_, K : _>\n\
         class C2<_> : Base<_>()\n\
         interface I<_> { fun m(x: List<_>): Map<_, _> }\n\
         class C3<_>(val p: _, q: _)\n\
         typealias A1<_> = Foo<_>\n\
         fun <K, _> foo6(): Foo<_> = TODO()\n\
         fun <K : _, _> foo7(): _ { }\n\
         fun <_> f4(x: _?) {}\n\
         fun <_> f5(x: List<List<_>>) {}\n\
         fun <_> f6(x: Array<out _>) {}\n\
         fun <_> f7(x: List<*>, y: _) {}\n\
         fun <_> List<_>.ext() {}\n",
    );
}

#[test]
fn a_property_type_vararg_and_function_type_are_not_checked() {
    assert_matches_kotlinc(
        "class C<_> { val x: _? = null }\n\
         typealias Al<_> = (_) -> _\n\
         fun <_> f1(vararg x: _) {}\n\
         fun <_> f2(g: (_) -> Int) {}\n\
         fun <_> f3(): (_) -> Int = TODO()\n\
         fun <_> f4(): Int = 0\n",
    );
}

#[test]
fn a_longer_underscore_name_is_named_like_a_single_one() {
    assert_matches_kotlinc(
        "class Foo<K>\n\
         fun <__> f(x: __, y: Foo<__>): __ = x\n",
    );
}
