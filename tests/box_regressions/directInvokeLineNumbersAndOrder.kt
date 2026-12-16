fun id(x: String): String = x

fun assignedLambda(): String {
    val a = "OK"
    val c = {
        val b = a
        b
    }.invoke()
    return c
}

fun assignedAnonymousFun(): String {
    val a = "OK"
    val c = (fun(): String {
        val b = a
        return b
    }).invoke()
    return c
}

fun singleParamExpr(): String =
    { s: String ->
        var ok = "O"
        ok += s
        ok
    }.invoke("K")

fun nestedLambdasExpr(): String =
    { k: String ->
        { o: String ->
            var ok = o
            ok += k
            ok
        }("O")
    }("K")

fun twoParamsExpr(): String =
    { a: String, b: String ->
        a + b
    }(
        "O",
        "K"
    )

fun refAssigned(): String {
    val c =
        (::id)
            .invoke(id("OK"))
    return c
}

fun refExpr(): String =
    (::id)
        .invoke(id("OK"))

fun box(): String {
    if (assignedLambda() != "OK") return "Fail assignedLambda"
    if (assignedAnonymousFun() != "OK") return "Fail assignedAnonymousFun"
    if (singleParamExpr() != "OK") return "Fail singleParamExpr"
    if (nestedLambdasExpr() != "OK") return "Fail nestedLambdasExpr"
    if (twoParamsExpr() != "OK") return "Fail twoParamsExpr"
    if (refAssigned() != "OK") return "Fail refAssigned"
    if (refExpr() != "OK") return "Fail refExpr"
    return "OK"
}
