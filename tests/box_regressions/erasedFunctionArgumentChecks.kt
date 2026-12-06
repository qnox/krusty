// FILE: Message.kt
internal interface Message {
    val text: String
}

internal class PlainMessage(override val text: String) : Message

// FILE: main.kt
@Suppress("UNCHECKED_CAST")
private fun <T> pass(value: Any?, run: (T) -> String): String = run(value as T)

@Suppress("UNCHECKED_CAST")
private fun <T> passReceiver(value: Any?, run: T.() -> String): String = (value as T).run()

private fun rejected(run: () -> String): Boolean = try {
    run()
    false
} catch (_: ClassCastException) {
    true
}

private val bridgeText = "OK"

fun box(): String {
    val message = PlainMessage("OK")
    if (pass<Message>(message) { it.text } != "OK") return "interface"
    if (!rejected { pass<Message>("wrong") { it.text } }) return "interface cast"
    if (!rejected { passReceiver<Message>("wrong") { text } }) return "receiver cast"
    if (!rejected { pass<PlainMessage>("wrong") { it.text } }) return "cross-file class cast"
    if (!rejected { pass<String>(1) { it } }) return "string cast"
    if (!rejected { pass<Int>(false) { it.toString() } }) return "scalar cast"
    if (!rejected { pass<Int?>(false) { it?.toString() ?: "null" } }) return "boxed scalar cast"
    if (pass<Int?>(null) { it?.toString() ?: "OK" } != "OK") return "nullable scalar"
    if (pass<() -> String>(::bridgeText) { it() } != "OK") return "property reference"
    return "OK"
}
