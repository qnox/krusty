// LANGUAGE: +NameBasedDestructuring
// WITH_STDLIB

data class DestructureEntryPair(val first: String, val second: Int)

class ExtTarget(val x: String, val y: String, val z: Int)

object ExtComponentHost {
    operator fun ExtTarget.component2() = y
}

operator fun ExtTarget.component1() = x

fun ExtComponentHost.runMemberExtension(target: ExtTarget): String {
    operator fun ExtTarget.component3() = z
    val block: (ExtTarget) -> String = { (
        a,
        b,
        c
    ) ->
        "$a$b$c"
    }
    return block(target)
}

fun box(): String {
    val items = listOf(DestructureEntryPair("a", 1), DestructureEntryPair("b", 2))
    val mapped = items.map { (
        val first,
        val second
    ) ->
        "$first:$second"
    }
    if (mapped.joinToString() != "a:1, b:2") return "FAIL mapped"

    val use: ((DestructureEntryPair) -> String) -> String = { f -> f(DestructureEntryPair("ok", 7)) }
    val splitRenamed = use { (
        val
        renamed
        =
        first,
        val _ = second
    ) ->
        renamed
    }
    if (splitRenamed != "ok") return "FAIL split"

    val (
        stmtA,
        stmtB
    ) = DestructureEntryPair("s", 9)
    if ("$stmtA$stmtB" != "s9") return "FAIL stmt"

    var withIndexSum = 0
    for ((val i = index, val elem = value) in items.withIndex()) {
        withIndexSum += i + elem.second
    }
    if (withIndexSum != 4) return "FAIL withIndex"

    val extResult = ExtComponentHost.runMemberExtension(ExtTarget("O", "K", 42))
    if (extResult != "OK42") return "FAIL ext"

    return "OK"
}
