// WITH_STDLIB

abstract class Base(val fn: () -> String)

interface IFn {
    operator fun invoke(): String
}

abstract class BaseFn(val fn: IFn)

object Obj : Base(run { { Obj.ok() } }) {
    fun ok() = "O"
}

class Host {
    companion object : Base(run { { Host.ok() } }) {
        fun ok() = "K"
    }
}

interface IHost {
    companion object : Base(run { { IHost.ok() } }) {
        fun ok() = "I"
    }
}

interface IHostAnon {
    companion object : BaseFn(
        object : IFn {
            override fun invoke(): String = IHostAnon.ok()
        }
    ) {
        class Nested {
            fun ok(): String = IHostAnon.ok()
        }

        fun makeAnon(): IFn = object : IFn {
            override fun invoke(): String = IHostAnon.ok()
        }

        fun ok() = "A"
    }
}

class Sec : Base {
    constructor() : super(run { { "S" } })
}

fun box(): String {
    val result =
        Obj.fn() +
            Host.Companion.fn() +
            IHost.Companion.fn() +
            IHostAnon.Companion.fn() +
            IHostAnon.Companion.Nested().ok() +
            IHostAnon.makeAnon()() +
            Sec().fn()
    if (result != "OKIAAAS") return "fail:$result"
    return "OK"
}
