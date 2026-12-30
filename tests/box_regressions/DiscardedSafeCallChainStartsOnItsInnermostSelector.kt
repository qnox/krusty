class Container(val n: Int)

class Spec(val containers: List<Container>?, val name: String?)

class Template(val spec: Spec?)

class Deployment(val template: Template?)

fun record(config: MutableMap<String, Int>, deployment: Deployment) {
    deployment.template
        ?.spec
        ?.containers
        ?.let { config["containers"] = it.size }
}

fun recordThenMark(config: MutableMap<String, Int>, deployment: Deployment) {
    deployment.template
        ?.spec
        ?.name
        ?.trim()
        ?.let { config["name"] = it.length }
    config["done"] = 1
}

fun box(): String {
    val config = mutableMapOf<String, Int>()
    record(config, Deployment(Template(Spec(listOf(Container(1), Container(2)), " n "))))
    recordThenMark(config, Deployment(Template(Spec(null, " n "))))
    if (config["containers"] != 2) return "containers=${config["containers"]}"
    if (config["name"] != 1) return "name=${config["name"]}"
    if (config["done"] != 1) return "done=${config["done"]}"
    val empty = mutableMapOf<String, Int>()
    record(empty, Deployment(null))
    recordThenMark(empty, Deployment(Template(null)))
    if (empty.keys != setOf("done")) return "empty=$empty"
    return "OK"
}
