class Box(val f: () -> String)

inline fun <R> one(s: String, block: (String) -> R): R = block(s)

inline fun <R> two(s: String, a: (String) -> R, b: (String) -> R): R =
    if (s.isEmpty()) b(s) else a(s)

fun viaOne(s: String): Box {
    return one(s) { tb ->
        Box {
            tb
        }
    }
}

fun viaNamed(s: String): Box {
    return one(
        s,
        block = { tb ->
            Box {
                tb
            }
        },
    )
}

fun viaTwo(s: String): Box {
    return two(
        s,
        a = { tb ->
            Box {
                tb
            }
        },
        b = { Box { "empty" } },
    )
}

fun viaFold(r: Result<String>): Box {
    return r.fold(
        onSuccess = { tb ->
            Box {
                tb
            }
        },
        onFailure = { Box { "failed" } },
    )
}

fun box(): String {
    if (viaOne("a").f() != "a") return "viaOne"
    if (viaNamed("b").f() != "b") return "viaNamed"
    if (viaTwo("c").f() != "c") return "viaTwo"
    if (viaTwo("").f() != "empty") return "viaTwo empty"
    if (viaFold(Result.success("d")).f() != "d") return "viaFold"
    if (viaFold(Result.failure(IllegalStateException())).f() != "failed") return "viaFold failure"
    return "OK"
}
