package statics

fun property(name: String): String? = System.getProperty(name)

fun parsed(text: String): Int = Integer.parseInt(text)

fun largest(first: Int, second: Int): Int = Math.max(first, second)

fun committed(value: Int): String = Integer.toString(value)
