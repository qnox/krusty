abstract class Step(val order: Int, val describe: () -> String)

class Pipeline(val name: String) {
    var described = 0

    fun stage(): Step {
        class Stage : Step(1, {
            described += 1
            "O" + name
        })
        return Stage()
    }
}

fun box(): String {
    val pipeline = Pipeline("K")
    val stage = pipeline.stage()
    if (stage.order != 1) return "Fail order: ${stage.order}"
    if (pipeline.described != 0) return "Fail: described before the call"
    val text = stage.describe()
    if (pipeline.described != 1) return "Fail described: ${pipeline.described}"
    return text
}
