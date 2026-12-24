//! An `inline` property accessor expands like an `inline fun`: kotlinc opens an inline frame
//! (`$i$f$getX`/`$i$f$setX` locals, `this_$iv`, nop markers, inlined line numbers and an SMAP) at
//! every use, so the caller's class bytes carry them.
use super::common;

const SOURCE: &str = "package store\n\
    \n\
    var backing = 1\n\
    \n\
    inline var counter: Int\n\
    \x20   get() = backing + 1\n\
    \x20   set(value) {\n\
    \x20       backing = value * 2\n\
    \x20   }\n\
    \n\
    class Box {\n\
    \x20   var stored = 0\n\
    \x20   inline var twice: Int\n\
    \x20       get() = stored * 2\n\
    \x20       set(value) {\n\
    \x20           stored = value\n\
    \x20       }\n\
    }\n\
    \n\
    fun use(box: Box): Int {\n\
    \x20   counter = 5\n\
    \x20   box.twice = counter\n\
    \x20   return box.twice + counter\n\
    }\n";

#[test]
fn inline_property_accessors_are_byte_identical_to_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "InlinePropertyAccessorFrames",
        SOURCE,
        "store/InlinePropertyAccessorFramesKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .expect("store/InlinePropertyAccessorFramesKt byte-identical to kotlinc");
}
