// WITH_STDLIB
// `equals` takes `Any?`: an argument of another type is unequal, and is never read as the
// receiver's type. That holds for every unsigned width and for value classes.

import kotlin.jvm.JvmInline

fun <T> ident(t: T): T = t

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: UInt)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val value: Int)

fun box(): String {
    val text: Any = "x"
    val nothing: Any? = null

    if (ident(5.toUByte()).equals(text)) return "UByte String"
    if (ident(5.toUShort()).equals(text)) return "UShort String"
    if (ident(5u).equals(text)) return "UInt String"
    if (ident(5uL).equals(text)) return "ULong String"

    if (ident(5.toUByte()).equals(nothing)) return "UByte null"
    if (ident(5.toUShort()).equals(nothing)) return "UShort null"
    if (ident(5u).equals(nothing)) return "UInt null"
    if (ident(5uL).equals(nothing)) return "ULong null"

    val direct = 5u
    val maybe: UInt? = ident(null)
    if (direct.equals(text)) return "direct UInt String"
    if (direct.equals(maybe)) return "UInt null UInt"
    val wide: Any = 5uL
    val word: Any = 5u
    val small: Any = 5.toUByte()
    val signed: Any = 5
    if (ident(5u).equals(wide)) return "UInt ULong"
    if (ident(5uL).equals(word)) return "ULong UInt"
    if (ident(5u).equals(small)) return "UInt UByte"
    if (ident(5u).equals(signed)) return "UInt Int"

    if (!ident(5u).equals(word)) return "UInt boxed UInt"
    if (!ident(5u).equals(5u)) return "UInt UInt"
    if (!ident(5uL).equals(5uL)) return "ULong ULong"
    if (ident(5u).equals(6u)) return "UInt other UInt"

    val count: Any = Count(5u)
    val id: Any = Id(5)
    if (ident(Count(5u)).equals(text)) return "Count String"
    if (ident(Count(5u)).equals(word)) return "Count UInt"
    if (!ident(Count(5u)).equals(count)) return "Count Count"
    if (ident(Id(5)).equals(text)) return "Id String"
    if (ident(Id(5)).equals(signed)) return "Id Int"
    if (!ident(Id(5)).equals(id)) return "Id Id"

    if (ident(5).equals(text)) return "Int String"
    return "OK"
}
