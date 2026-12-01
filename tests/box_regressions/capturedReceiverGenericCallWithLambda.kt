// A generic call on members of a star-projected receiver, with a trailing lambda, binds the call's
// type variables to captures of the receiver's projection (the shape of a build controller that
// fetches a model with the parameter class and initializer of a `Parameter<*>`).
import java.util.function.Consumer

class Parameter<P : Any>(val parameterClass: Class<P>, val parameterInitializer: Consumer<P>)

class Noop : Consumer<String> {
    override fun accept(t: String) {}
}

class Controller {
    var fetched = 0

    fun <M : Any, P : Any> fetch(modelClass: Class<M>, parameterClass: Class<P>, initializer: Consumer<in P>): Int {
        fetched++
        return modelClass.simpleName.length + parameterClass.simpleName.length
    }

    fun <M : Any, P : Any> fetchWith(modelClass: Class<M>, parameterClass: Class<P>, block: (P) -> Unit): Int {
        fetched++
        return modelClass.simpleName.length + parameterClass.simpleName.length
    }
}

fun viaParameter(controller: Controller, parameter: Parameter<*>): Int =
    controller.fetch(String::class.java, parameter.parameterClass, parameter.parameterInitializer)

fun viaLambda(controller: Controller, parameter: Parameter<*>): Int =
    controller.fetchWith(String::class.java, parameter.parameterClass) { _ -> }

fun viaLocal(controller: Controller, parameter: Parameter<*>): Int {
    val alias = parameter
    return controller.fetch(String::class.java, alias.parameterClass, alias.parameterInitializer)
}

fun box(): String {
    val controller = Controller()
    val noop: Consumer<String> = Noop()
    val parameter = Parameter(String::class.java, noop)
    if (viaParameter(controller, parameter) != 6 + 6) return "parameter"
    if (viaLambda(controller, parameter) != 6 + 6) return "lambda"
    if (viaLocal(controller, parameter) != 6 + 6) return "local"
    if (controller.fetched != 3) return "fetched ${controller.fetched}"
    return "OK"
}
