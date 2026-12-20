// WITH_STDLIB

private inline fun <T> idInline(x: T): T = x

private class Resource {
    var closed = false
    inline fun <R> use(block: (Resource) -> R): R {
        try {
            return block(this)
        } finally {
            closed = true
        }
    }
}

private fun testRun(): String =
    run {
        val s = "O"
        val r = { Result.success(s) }
        idInline(r().getOrNull()!!)
    }

private fun testLet(input: String): String =
    input.let {
        val local = it
        idInline(local)
    }

private fun testWith(input: String): String =
    with(input) {
        val local = this
        idInline(local)
    }

private fun testApply(a: String): String =
    a.apply {
        val local = this
        idInline(local)
    }

private fun testAlso(a: String): String {
    a.also {
        val local = it
        idInline(local)
    }
    return a
}

private fun testNestedAndUse(): String {
    val nested = run {
        val outer = "O"
        run {
            val inner = outer + "K"
            idInline(inner)
        }
    }
    val res = Resource()
    val fromUse = res.use {
        val s = nested
        s
    }
    return if (res.closed) fromUse else "not closed"
}

fun box(): String {
    if (testRun() != "O") return "fail run"
    if (testLet("K") != "K") return "fail let"
    if (testWith("OK") != "OK") return "fail with"
    if (testApply("O") != "O") return "fail apply"
    if (testAlso("K") != "K") return "fail also"
    if (testNestedAndUse() != "OK") return "fail nested/use"
    return "OK"
}
