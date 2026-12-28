@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Mark

@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Named(val name: String)

fun hold(block: () -> String): String = block()

fun both(first: Int, block: (Int) -> Int): Int = block(first)

fun box(): String {
    val plain = hold @Mark { "O" }
    val several = hold @Mark @Named("K") { "K" }
    val withArguments = both(1) @Named("one") { it + 1 }
    val labelled = hold @Mark l@{ return@l "L" }
    val lineBreak = hold @Mark
    { "B" }
    val bracketed = hold @[Mark Named("bracketed")] { "R" }
    val all = plain + several + labelled + lineBreak + bracketed
    return if (withArguments == 2 && all == "OKLBR") "OK" else "withArguments=$withArguments all=$all"
}
