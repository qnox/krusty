class Designer {
    var count = 0
    fun build(): Int = count
}

class Holder(val label: String) {
    operator fun invoke(): String = label
}

// The local `designer` has no `invoke`, so the call resolves to the parameter it shadows.
fun patch(designer: Designer.() -> Unit): Int {
    val designer = Designer()
    designer.designer()
    return designer.build()
}

fun twice(step: Designer.() -> Unit): Int {
    val step = Designer()
    step.step()
    step.step()
    return step.build()
}

fun box(): String {
    if (patch { count += 5 } != 5) return "patch"
    if (twice { count += 2 } != 4) return "twice"
    val holder = Holder("held")
    if (holder() != "held") return "invoke"
    return "OK"
}
