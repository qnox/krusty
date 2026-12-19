// A library class whose primary constructor takes a vararg is only reached through a member of
// the library, and source code never constructs it.
// MODULE: lib
class Phase(val name: String)

open class Pipeline(vararg phases: Phase) {
    val attributes = ArrayList<String>()
}

fun registrySize(pipeline: Pipeline): Int = pipeline.attributes.size

fun noPipeline(): Pipeline? = null

// MODULE: main(lib)
fun box(): String {
    val pipeline = noPipeline()
    return if (pipeline == null) "OK" else registrySize(pipeline).toString()
}
