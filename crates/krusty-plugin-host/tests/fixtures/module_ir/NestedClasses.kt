package nested

class Outer(val seed: Int) {
    class Builder {
        var size: Int = 0

        fun build(): Outer = Outer(size)

        class Step(val next: Builder)
    }

    fun read(): Int = Tools.one() + seed

    fun inside(): Outer = create()

    fun insideRead(): Int = none + hits

    object Tools {
        fun one(): Int = 1
    }

    interface Listener {
        fun on(value: Int): Int {
            return value
        }
    }

    companion object {
        val none: Int = 0

        fun create(): Outer = Outer(none)

        var hits: Int = 0

        private fun hidden(): Int = none
    }
}

class Named {
    companion object Factory {
        fun make(): Named = Named()

        class Deep
    }
}

private class Secret {
    internal class Inside
}

fun use(): Outer = Outer.create()

fun build(builder: Outer.Builder): Outer = builder.build()

fun step(builder: Outer.Builder): Outer.Builder.Step = Outer.Builder.Step(builder)

fun none(): Int = Outer.none

fun named(): Named = Named.make()

fun factory(): Named.Factory = Named

fun hit() {
    Outer.hits = 1
    Outer.Companion.hits = Outer.hits
}

fun qualified(): Int = nested.Outer.none + Outer.Companion.none + Outer.Tools.one()

fun built(): Outer.Builder = nested.Outer.Builder()
