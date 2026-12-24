// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType +CompanionBlocksAndExtensions

class Tone
context(label: String)
companion val Tone.required: Tone get() = Tone()

fun consume(value: Tone): Tone = value

fun unavailable() {
    val selected: Tone = required
    consume(required)
    Tone.required
}

fun withContext(): Tone = with("label") {
    val selected: Tone = required
    consume(required)
    selected
}
