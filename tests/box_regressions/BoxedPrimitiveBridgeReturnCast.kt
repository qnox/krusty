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
