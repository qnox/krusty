// An elvis over a value class that a returned `try` yields merges on the carrier and is boxed once:
// boxing the arms through `Integer.valueOf` and casting to the class threw inside the `try`, where
// the `catch` swallowed it.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val v: Int)

fun inBody(x: Id?): Id? = try { x ?: Id(4) } catch (e: Exception) { null }

fun inHandler(x: Id?): Id? = try { throw IllegalStateException("x") } catch (e: Exception) { x ?: Id(5) }

fun chained(x: Id?, y: Id?): Id? = try { x ?: y ?: Id(6) } catch (e: Exception) { null }

fun withReturn(x: Id?, b: Boolean): Id? {
    return try { x ?: if (b) return Id(1) else Id(2) } catch (e: Exception) { null }
}

fun box(): String {
    val got = "${inBody(null)};${inBody(Id(2))};${inHandler(null)};${inHandler(Id(3))};" +
        "${chained(null, null)};${chained(null, Id(7))};${chained(Id(8), Id(9))};" +
        "${withReturn(null, true)};${withReturn(null, false)};${withReturn(Id(3), true)}"
    val expected = "Id(v=4);Id(v=2);Id(v=5);Id(v=3);Id(v=6);Id(v=7);Id(v=8);Id(v=1);Id(v=2);Id(v=3)"
    return if (got == expected) "OK" else got
}
