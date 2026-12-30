// A lifted local function captures only the type parameters declared outside it. Builder inference
// can carry the parameter of a local class into the type of an enclosing expression, which does
// not make the enclosing function generic.

class Buildee<CT> {
    private var value: CT? = null

    fun yield(arg: CT) {
        value = arg
    }
}

fun <FT> build(instructions: Buildee<FT>.() -> Unit): Buildee<FT> = Buildee<FT>().apply(instructions)

fun localClassParameter() {
    fun lifted() {
        val buildee = build {
            class Local<T> {
                fun initialize() {
                    yield(this)
                }
            }
            Local<Int>().initialize()
        }
    }
    lifted()
}

fun innerLambdaLocalClass() {
    fun lifted() {
        val buildee = build {
            val initialize = {
                class Local<T> {
                    fun initialize() {
                        yield(this)
                    }
                }
                Local<Int>().initialize()
            }
            initialize()
        }
    }
    lifted()
}

fun <O> enclosingParameterStillCaptured(outer: O): O {
    fun lifted(): O {
        class Local<T> {
            fun initialize(): Buildee<T> = build {}
        }
        Local<O>().initialize()
        return outer
    }
    return lifted()
}

fun box(): String {
    localClassParameter()
    innerLambdaLocalClass()
    return enclosingParameterStillCaptured("OK")
}
