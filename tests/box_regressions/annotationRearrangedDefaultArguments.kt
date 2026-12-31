// ISSUE: KT-73845
// An annotation parameter's default constructs another annotation and names its arguments out of
// declaration order, leaving one of them to its own default.

annotation class Tag(val name: String = "none")

annotation class Route(
    val path: String = "Fail: the default path",
    val tags: Array<Tag>,
    val retries: Int = 0
)

annotation class Endpoint(
    val route: Route = Route(retries = 3, tags = [Tag("O"), Tag()], path = "K")
)

fun box(): String {
    val route = Endpoint().route
    if (route.retries != 3) return "Fail retries: ${route.retries}"
    if (route.tags.size != 2) return "Fail tag count: ${route.tags.size}"
    if (route.tags[1].name != "none") return "Fail defaulted tag: ${route.tags[1].name}"
    return route.tags[0].name + route.path
}
