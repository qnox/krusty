typealias First = (String) -> String
typealias Second = (First) -> String

fun useSecond(handler: Second): String = handler { value -> value }

fun box(): String = useSecond { first -> first("OK") }
