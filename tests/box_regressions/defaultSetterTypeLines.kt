// WITH_STDLIB
package setters

var list: List<
    String
> = listOf(
    "start"
)

var hook: ((
    value: String
) -> Unit)? = null

var total: Int =
    1

fun box(): String {
    list = listOf("OK")
    hook = null
    total = 0
    return list[total]
}
