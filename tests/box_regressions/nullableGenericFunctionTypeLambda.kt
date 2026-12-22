class NullableBox<T>(val value: T?)

class NullableCallback<T>(val transform: ((Int) -> T)?)

class GenericNullableHolder {
    fun <T> wrap(value: T?): T? = value
}

fun box(): String {
    val explicit = NullableBox<(String) -> String>({ s -> s })
    val trailing = NullableBox<(String) -> String> { s -> s + "!" }
    val implicitIt = NullableBox<(Int) -> Int>({ it + 1 })
    val twoParams = NullableBox<(Int, String) -> String>({ n, s -> "$s:$n" })
    val receiverFn = NullableBox<String.() -> Int>({ length })
    val explicitNullable = NullableBox<((Int) -> Int)?>({ x -> x * 2 })
    val expected: NullableBox<(String) -> String> = NullableBox({ s -> s + "K" })
    val callback = NullableCallback<List<String>>({ emptyList() })
    val wrapped = GenericNullableHolder().wrap<(String) -> String>({ s -> s })

    if (explicit.value?.invoke("ok") != "ok") return "fail explicit"
    if (trailing.value?.invoke("go") != "go!") return "fail trailing"
    if (implicitIt.value?.invoke(4) != 5) return "fail it"
    if (twoParams.value?.invoke(3, "x") != "x:3") return "fail twoParams"
    if (receiverFn.value?.invoke("abc") != 3) return "fail receiverFn"
    if (explicitNullable.value?.invoke(6) != 12) return "fail explicitNullable"
    if (expected.value?.invoke("O") != "OK") return "fail expected"
    if (callback.transform?.invoke(1)?.isEmpty() != true) return "fail callback"
    if (wrapped?.invoke("w") != "w") return "fail wrapped"
    return "OK"
}
