// KOTLINC_VERSION: [2.5.0,)
// kotlinc 2.4 crashes lowering a reference that binds a receiver and a context
// (JvmContextualReferenceBindingSeveralValuesCrashes), so the program has no 2.4 oracle.
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
// References converted to a fun interface bind two context arguments, and a second group also
// binds a receiver and leaves a default argument out. Wrappers are equal exactly when they bind
// equal values.

fun interface Render {
    fun text(): String
}

fun keep(render: Render): Render = render

context(unit: String, amount: Int)
fun plain(): String = "$amount$unit"

object Frame {
    context(unit: String, amount: Int)
    fun framed(close: String = "]"): String = "[" + amount + unit + close
}

fun box(): String {
    val plainKg: Render = context("kg", 2) { keep(::plain) }
    val plainLb: Render = context("lb", 3) { keep(::plain) }
    val plainKgAgain: Render = context("kg", 2) { keep(::plain) }

    if (plainKg.text() != "2kg") return "Fail plainKg: ${plainKg.text()}"
    if (plainLb.text() != "3lb") return "Fail plainLb: ${plainLb.text()}"
    if (plainKg == plainLb) return "Fail: references binding different contexts are equal"
    if (plainKg != plainKgAgain) return "Fail: references binding equal contexts differ"
    if (plainKg.hashCode() != plainKgAgain.hashCode()) return "Fail: equal references hash differently"

    val framedKg: Render = context("kg", 2) { keep(Frame::framed) }
    val framedLb: Render = context("lb", 3) { keep(Frame::framed) }
    val framedKgAgain: Render = context("kg", 2) { keep(Frame::framed) }

    if (framedKg.text() != "[2kg]") return "Fail framedKg: ${framedKg.text()}"
    if (framedLb.text() != "[3lb]") return "Fail framedLb: ${framedLb.text()}"
    if (framedKg == framedLb) return "Fail: adapted references binding different contexts are equal"
    if (framedKg != framedKgAgain) return "Fail: adapted references binding equal contexts differ"
    if (framedKg.hashCode() != framedKgAgain.hashCode()) return "Fail: equal adapted references hash differently"
    if (plainKg == framedKg) return "Fail: references to different functions are equal"

    return "OK"
}
