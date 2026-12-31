// WITH_STDLIB

class Resource(val id: String, val externalId: String)

fun externalIdOf(resources: List<Resource>): String =
    resources
        .find { it.id == "a" }!!
        .externalId

fun resourceOf(resources: List<Resource>): Resource =
    resources
        .find { it.id == "b" }!!

fun box(): String {
    val resources = listOf(Resource("a", "OK"), Resource("b", "x"))
    return if (resourceOf(resources).externalId == "x") externalIdOf(resources) else "fail"
}
