class TemporaryCollector {
    private val currentScope = mutableSetOf<String>()

    fun collectInfo(): String {
        val outerTag = "captured-inline"
        val siblingTag = "captured-sibling"
        var scopeVisits = 0
        val secondObject = object {
            fun label(): String = "second"
        }
        val visitor = object {
            var localVars = mutableSetOf<String>()

            fun addVar(name: String) {
                currentScope += name
                localVars.add(name)
            }

            fun siblingSummary(): String = "$siblingTag:${localVars.size}"

            private inline fun <T> withNewScope(block: () -> T): T {
                scopeVisits += 1
                val localVarsBackup = localVars
                try {
                    localVars = mutableSetOf()
                    return block()
                } finally {
                    currentScope -= localVars
                    currentScope += outerTag
                    localVars = localVarsBackup
                }
            }

            fun run(): String {
                addVar("keep")
                val nested = withNewScope {
                    addVar("temp")
                    val inner = localVars.joinToString(",")
                    "inner=$inner"
                }
                return "$nested|${siblingSummary()}|hasKeep=${"keep" in currentScope}|hasTemp=${"temp" in currentScope}|hasOuter=${outerTag in currentScope}|visits=$scopeVisits|${secondObject.label()}"
            }
        }
        return visitor.run()
    }
}

class Holder {
    private val helper = object {
        var count = 0

        inline fun run(block: () -> Int): Int {
            count += 1
            return block()
        }
    }

    fun use(): Int = helper.run { 20 } + helper.run { 22 }
}

fun localNamed(): String {
    val prefix = "named"
    class Counter {
        var value = 10

        inline fun step(delta: () -> Int): Int {
            value += delta()
            return value
        }

        fun summary(): String = "$prefix:${step { 5 }}"
    }
    return Counter().summary()
}

class ClassMethodLocalCapture(private val classTag: String) {
    fun run(localTag: String): String {
        var count = 1
        class LocalWorker {
            var localState = 10

            private fun inferredSiblingHelper() = "$localState"

            private fun unusedSibling(): String = "unused"

            private inline fun combine(block: () -> Int): String {
                val tag = classTag
                count += block()
                localState += 1
                return "$tag:$localTag:$count:${inferredSiblingHelper()}"
            }

            fun execute(): String = combine { 2 }
        }
        return LocalWorker().execute()
    }
}

fun box(): String {
    val c = TemporaryCollector().collectInfo()
    val expectedC = "inner=temp|captured-sibling:1|hasKeep=true|hasTemp=false|hasOuter=true|visits=1|second"
    if (c != expectedC) return "collector: $c"

    val h = Holder().use()
    if (h != 42) return "holder: $h"

    val n = localNamed()
    if (n != "named:15") return "localNamed: $n"

    val lc = ClassMethodLocalCapture("cls").run("loc")
    if (lc != "cls:loc:3:11") return "localClassCapture: $lc"

    return "OK"
}
