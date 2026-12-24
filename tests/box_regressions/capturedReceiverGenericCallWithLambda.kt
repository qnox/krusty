// A generic call on members of a star-projected receiver, with a lambda argument, binds the call's
// type variables to captures of the receiver's projection (the shape of a build controller that
// fetches a model with the parameter class and initializer of a `Parameter<*>`).
import kotlin.reflect.KClass

class Parameter<P : Any>(val parameterClass: KClass<P>, val parameterInitializer: (P) -> Unit)

class Controller {
    var fetched = 0

    fun <M : Any, P : Any> fetch(modelClass: KClass<M>, parameterClass: KClass<P>, initializer: (P) -> Unit): Int {
        fetched++
        return modelClass.simpleName!!.length + parameterClass.simpleName!!.length
    }
}

fun viaMembers(controller: Controller, parameter: Parameter<*>): Int =
    controller.fetch(String::class, parameter.parameterClass, parameter.parameterInitializer)

fun viaLambda(controller: Controller, parameter: Parameter<*>): Int =
    controller.fetch(String::class, parameter.parameterClass) { _ -> }

fun viaLocal(controller: Controller, parameter: Parameter<*>): Int {
    val alias = parameter
    return controller.fetch(String::class, alias.parameterClass, alias.parameterInitializer)
}

fun noop(value: String) {}

fun box(): String {
    val controller = Controller()
    val parameter = Parameter(String::class, ::noop)
    if (viaMembers(controller, parameter) != 6 + 6) return "members"
    if (viaLambda(controller, parameter) != 6 + 6) return "lambda"
    if (viaLocal(controller, parameter) != 6 + 6) return "local"
    if (controller.fetched != 3) return "fetched ${controller.fetched}"
    return "OK"
}
