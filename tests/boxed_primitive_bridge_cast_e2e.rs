//! Differential bytecode-identity checks for boxed primitive bridge return and parameter casts
//! (`valueOf` followed by `checkcast` when the bridge target is a narrower reference type such as
//! `Number` or `Comparable`, omitted for `Object` and exact wrapper returns, and omitted after
//! value-class / unsigned `box-impl`).

use super::common;

fn assert_byte_identical_and_ok(stem: &str, source: &str, classes: &[&str]) {
    let classpath = [common::stdlib_jar()];
    for class in classes {
        match common::byte_diff_against_kotlinc_cp(stem, source, class, &classpath) {
            Some(Ok(())) => {}
            Some(Err(error)) => panic!("{stem}/{class}: {error}"),
            None => panic!("{stem}/{class}: reference kotlinc unavailable"),
        }
    }
    let output =
        common::compile_and_run_box(source, stem, &classpath, Some(&common::jdk_modules()))
            .unwrap_or_else(|| panic!("{stem}: box runner failed to compile/execute"));
    assert_eq!(output, "OK", "{stem}: unexpected box() output: {output:?}");
}

#[test]
fn boxed_primitive_return_bridges_cast_to_narrower_reference_targets_and_match_kotlinc() {
    let source = r#"
interface INum { fun foo(): Number }
interface IComp { fun foo(): Comparable<Int> }
interface IAny { fun foo(): Any }
interface INullInt { fun foo(): Int? }
interface ISer { fun foo(): java.io.Serializable }

open class BaseInt {
    open fun foo(): Int = 42
}

class ChildNum : BaseInt(), INum
class ChildComp : BaseInt(), IComp
class ChildAny : BaseInt(), IAny
class ChildNullInt : BaseInt(), INullInt
class ChildSer : BaseInt(), ISer

open class BaseLong { open fun bar(): Long = 7L }
interface ILongNum { fun bar(): Number }
class ChildLongNum : BaseLong(), ILongNum

open class BaseBool { open fun baz(): Boolean = true }
interface IBoolComp { fun baz(): Comparable<Boolean> }
class ChildBoolComp : BaseBool(), IBoolComp

open class BaseChar { open fun ch(): Char = 'a' }
interface ICharComp { fun ch(): Comparable<Char> }
class ChildCharComp : BaseChar(), ICharComp

interface ITag
@JvmInline
value class TaggedVal(val x: Int) : ITag, Comparable<TaggedVal> {
    override fun compareTo(other: TaggedVal): Int = x - other.x
}
interface IValTag { fun getVal(): ITag }
interface IValComp { fun getVal(): Comparable<TaggedVal> }
open class BaseTaggedVal { open fun getVal(): TaggedVal = TaggedVal(9) }
class ChildValTag : BaseTaggedVal(), IValTag
class ChildValComp : BaseTaggedVal(), IValComp

interface ICompU { fun getU(): Comparable<UInt> }
open class BaseU { open fun getU(): UInt = 13u }
class ChildUComp : BaseU(), ICompU

fun box(): String {
    val n: INum = ChildNum()
    val c: IComp = ChildComp()
    val a: IAny = ChildAny()
    val ni: INullInt = ChildNullInt()
    val s: ISer = ChildSer()
    val l: ILongNum = ChildLongNum()
    val b: IBoolComp = ChildBoolComp()
    val ch: ICharComp = ChildCharComp()
    val vt: IValTag = ChildValTag()
    val vc: IValComp = ChildValComp()
    val u: ICompU = ChildUComp()
    return if (
        n.foo().toInt() == 42 &&
        c.foo().compareTo(42) == 0 &&
        a.foo() == 42 &&
        ni.foo() == 42 &&
        s.foo() == 42 &&
        l.bar().toLong() == 7L &&
        b.baz().compareTo(true) == 0 &&
        ch.ch().compareTo('a') == 0 &&
        (vt.getVal() as TaggedVal).x == 9 &&
        vc.getVal().compareTo(TaggedVal(9)) == 0 &&
        u.getU().compareTo(13u) == 0
    ) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok(
        "BoxedPrimitiveBridgeReturnCast",
        source,
        &[
            "ChildNum",
            "ChildComp",
            "ChildAny",
            "ChildNullInt",
            "ChildSer",
            "ChildLongNum",
            "ChildBoolComp",
            "ChildCharComp",
            "ChildValTag",
            "ChildValComp",
            "ChildUComp",
            "BoxedPrimitiveBridgeReturnCastKt",
        ],
    );
}

#[test]
fn boxed_primitive_parameter_bridges_cast_to_narrower_reference_targets_and_match_kotlinc() {
    let source = r#"
interface IIntParam { fun bar(x: Int): String }
open class BaseNumParam<T : Number> {
    open fun bar(x: T): String = "num:$x"
}
class ChildParamNum : BaseNumParam<Int>(), IIntParam

open class BaseCompParam<T : Comparable<T>> {
    open fun baz(x: T): String = "comp:$x"
}
interface IIntCompParam { fun baz(x: Int): String }
class ChildParamComp : BaseCompParam<Int>(), IIntCompParam

open class BaseAnyParam<T> {
    open fun qux(x: T): String = "any:$x"
}
interface IIntAnyParam { fun qux(x: Int): String }
class ChildParamAny : BaseAnyParam<Int>(), IIntAnyParam

fun box(): String {
    val p1: IIntParam = ChildParamNum()
    val p2: IIntCompParam = ChildParamComp()
    val p3: IIntAnyParam = ChildParamAny()
    return if (
        p1.bar(1) == "num:1" &&
        p2.baz(2) == "comp:2" &&
        p3.qux(3) == "any:3"
    ) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok(
        "BoxedPrimitiveBridgeParamCast",
        source,
        &[
            "ChildParamNum",
            "ChildParamComp",
            "ChildParamAny",
            "BoxedPrimitiveBridgeParamCastKt",
        ],
    );
}
