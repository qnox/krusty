// WITH_STDLIB

fun box(): String = sequenceOf("OK", 5).filterIsInstance<String>().first()
