// WITH_STDLIB
import kotlin.test.assertEquals

class Value<T>(val value: T)

class Entry(
    val body: Value<*>?,
    val number: Value<out Number>,
)

fun box(): String {
    val entry = Entry(Value("OK"), Value(2))
    assertEquals("OK", entry.body?.value)
    val observed = entry.body?.value
    assertEquals("OK", observed)
    assertEquals<Any?>("OK", entry.body?.value)
    val expectedNumber: Number = 2
    assertEquals(expectedNumber, entry.number.value)
    return "OK"
}
