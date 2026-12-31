// An inner class of an anonymous object, created in a property initializer of an enum entry, reads
// properties of that entry.
enum class Planet {
    EARTH {
        val moons = 1
        val head = "O"

        val summary = object {
            inner class Line(val tail: String) {
                val text = head + tail

                fun moonCount() = moons
            }

            val line = Line("K")

            fun describe() = if (line.moonCount() == 1) line.text else "Fail moons: ${line.moonCount()}"
        }

        override val report = summary.describe()
    };

    abstract val report: String
}

fun box() = Planet.EARTH.report
