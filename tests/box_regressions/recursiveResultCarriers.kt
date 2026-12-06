private val first: DeepRecursiveFunction<Int, String> = DeepRecursiveFunction { depth ->
    if (depth == 0) "O" else second.callRecursive(depth - 1)
}

private val second: DeepRecursiveFunction<Int, String> = DeepRecursiveFunction { depth ->
    if (depth == 0) "K" else first.callRecursive(depth - 1)
}

fun box(): String = first(1024) + second(1024)
