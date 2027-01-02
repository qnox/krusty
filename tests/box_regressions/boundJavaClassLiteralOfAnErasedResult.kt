// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `KClass.java` exists on the JVM only.
class Row(val n: Int)

fun javaClassOf(rows: List<Row>): String = rows[0]::class.java.simpleName

fun box(): String {
    if (javaClassOf(listOf(Row(1))) != "Row") return "fail java class"
    return "OK"
}
