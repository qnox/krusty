class Row(val n: Int)

class Wide(val n: Int)

fun kotlinClass(rows: List<Row>): String? = rows[0]::class.simpleName

fun fromMap(rows: Map<String, Wide>): String? = rows.getValue("a")::class.simpleName

fun box(): String {
    if (kotlinClass(listOf(Row(1))) != "Row") return "fail kotlin class"
    if (fromMap(mapOf("a" to Wide(1))) != "Wide") return "fail map value"
    return "OK"
}
