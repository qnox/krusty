//! Overload resolution must consider SPREADING trailing arguments into a `vararg` extension's packed
//! array. `"a.b.".trimEnd('.')` matches one `Char` against `CharArray`'s ELEMENT — nothing "fit" the
//! array parameter, so the resolver fell through to whichever same-name overload came first,
//! `trimEnd(predicate: (Char) -> Boolean)`, and reported the mis-pick as a bogus type error on the
//! argument ("inferred type is Char but Function was expected").
//!
//! The receiver-specificity half matters just as much: `String.trimEnd(vararg Char): String` and
//! `CharSequence.trimEnd(vararg Char): CharSequence` are both spreadable for a `String` receiver, and
//! picking the `CharSequence` one type-checks and then fails as "expected 'String', actual
//! 'kotlin/CharSequence'". These run on the JVM, so a wrong pick shows up as a wrong VALUE too.

use super::common;

#[test]
fn vararg_extension_spread_over_trailing_args_runs() {
    let src = "fun box(): String {\n\
val one: String = \"a.b.\".trimEnd('.')\n\
if (one != \"a.b\") return \"f1: \" + one\n\
val many: String = \"xxhixx\".trim('x')\n\
if (many != \"hi\") return \"f2: \" + many\n\
val several: String = \"ab..!!\".trimEnd('!', '.')\n\
if (several != \"ab\") return \"f3: \" + several\n\
val none: String = \"a.b\".trimEnd()\n\
if (none != \"a.b\") return \"f4: \" + none\n\
return \"OK\"\n\
}\n";
    common::expect_box_ok_with_stdlib(src, "VE");
}
