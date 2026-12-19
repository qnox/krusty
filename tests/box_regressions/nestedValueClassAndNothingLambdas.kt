// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val raw: String)

fun interface TagSam {
    fun format(tag: Tag): String
}

fun takeTag(f: (Tag) -> String): String = f(Tag("v"))

fun takeText(f: (String) -> String): String = f("t")

fun takeSam(sam: TagSam): String = sam.format(Tag("s"))

fun failWith(message: String): Nothing = throw IllegalStateException(message)

fun runNothing(block: () -> Nothing): String =
    try {
        block()
    } catch (e: IllegalStateException) {
        e.message ?: "null"
    }

fun box(): String {
    val a = takeTag { outer -> takeText { inner -> outer.raw + ":" + inner } }
    if (a != "v:t") return "FAIL a=$a"

    val b = takeTag { first -> takeTag { second -> first.raw + "+" + second.raw } }
    if (b != "v+v") return "FAIL b=$b"

    val c = takeText { outer -> takeTag { inner -> outer + "=" + inner.raw } }
    if (c != "t=v") return "FAIL c=$c"

    val d = runNothing {
        val rendered = takeText { item -> "err:$item" }
        failWith(rendered)
    }
    if (d != "err:t") return "FAIL d=$d"

    val e = takeTag { outer -> takeSam(TagSam { inner -> outer.raw + "/" + inner.raw }) }
    if (e != "v/s") return "FAIL e=$e"

    val f = takeSam(TagSam { outer -> takeTag { inner -> outer.raw + "\\" + inner.raw } })
    if (f != "s\\v") return "FAIL f=$f"

    return "OK"
}
