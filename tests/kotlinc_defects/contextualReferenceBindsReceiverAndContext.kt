// LANGUAGE: +ContextParameters +CallableReferencesToContextual

object Holder {
    context(prefix: String)
    fun tagged(): String = prefix + "K"
}

// Never called: the carrier a release without the defect builds needs a Kotlin 2.5 runtime, so the
// program only compiles it.
fun bindsReceiverAndContext(): () -> String = context("O") { Holder::tagged }

fun box(): String = "OK"
