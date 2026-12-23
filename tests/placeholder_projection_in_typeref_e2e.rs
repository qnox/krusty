//! A `_` written where a type reference needs a type (outside a call's explicit type arguments)
//! is `PLACEHOLDER_PROJECTION_IN_TYPEREF`. Every program goes through kotlinc and the complete
//! reports are compared, names included.

use super::common;

#[test]
fn a_placeholder_in_a_type_reference_is_named_in_every_position() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "class Foo<K>\n\
             fun parameter(x: _) {}\n\
             fun argument(x: Foo<_>) {}\n\
             fun nested(x: Foo<Foo<_>>) {}\n\
             fun _.receiver() {}\n\
             fun Foo<_>.argumentReceiver() {}\n\
             class Super : _\n\
             class Bound<K : _>\n\
             class WhereBound<K> where K : _\n\
             typealias Alias<T> = Foo<_>\n\
             val property: _ = TODO()\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}
