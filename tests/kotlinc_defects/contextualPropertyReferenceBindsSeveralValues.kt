// LANGUAGE: +ContextParameters +CallableReferencesToContextual

context(first: String, second: Int)
val joined: String
    get() = first + second

// Never called: the carrier a release without the defect builds needs a Kotlin 2.5 runtime, so the
// program only compiles it.
fun bindsSeveralContexts(): () -> String = context("O", 1) { ::joined }

fun box(): String = "OK"
