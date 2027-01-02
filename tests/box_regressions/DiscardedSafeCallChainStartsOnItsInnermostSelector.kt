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

fun finallyUsed(out: MutableList<String?>, deployment: Deployment, fail: Boolean) {
    try {
        if (fail) throw IllegalStateException("boom")
        out.add("try")
    } finally {
        out.add(
            deployment.template
                ?.spec
                ?.name
                ?.trim()
        )
        val kept = deployment.template
            ?.spec
            ?.name
        out.add(kept)
    }
}

fun finallyDiscarded(config: MutableMap<String, Int>, deployment: Deployment, fail: Boolean) {
    try {
        if (fail) throw IllegalStateException("boom")
        config["try"] = 1
    } finally {
        deployment.template
            ?.spec
            ?.name
            ?.trim()
            ?.let { config["finallyName"] = it.length }
    }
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

    val used = mutableListOf<String?>()
    finallyUsed(used, Deployment(Template(Spec(null, " hi "))), false)
    if (used != listOf("try", "hi", " hi ")) return "usedNormal=$used"
    val usedNull = mutableListOf<String?>()
    finallyUsed(usedNull, Deployment(null), false)
    if (usedNull != listOf("try", null, null)) return "usedNull=$usedNull"
    val usedThrow = mutableListOf<String?>()
    try {
        finallyUsed(usedThrow, Deployment(Template(Spec(null, " ex "))), true)
        return "usedThrowNoEx"
    } catch (_: IllegalStateException) {
    }
    if (usedThrow != listOf("ex", " ex ")) return "usedThrow=$usedThrow"

    val finDisc = mutableMapOf<String, Int>()
    finallyDiscarded(finDisc, Deployment(Template(Spec(null, " abc "))), false)
    if (finDisc != mapOf("try" to 1, "finallyName" to 3)) return "finDisc=$finDisc"
    val finDiscNull = mutableMapOf<String, Int>()
    finallyDiscarded(finDiscNull, Deployment(null), false)
    if (finDiscNull != mapOf("try" to 1)) return "finDiscNull=$finDiscNull"
    val finDiscThrow = mutableMapOf<String, Int>()
    try {
        finallyDiscarded(finDiscThrow, Deployment(Template(Spec(null, " ab "))), true)
        return "finDiscThrowNoEx"
    } catch (_: IllegalStateException) {
    }
    if (finDiscThrow != mapOf("finallyName" to 2)) return "finDiscThrow=$finDiscThrow"
    return "OK"
}
