// A declaration that a superclass overrides is not a member of the subclass, however much shorter
// the interface path to it is: `Room` reaches `Contact.owner` through `Group` in two steps and the
// override in `AbstractContact` in three (mirai's `GroupImpl.bot`).

interface Owner {
    val plain: String
}

class Local(override val plain: String) : Owner {
    val extra: String get() = "K"
}

interface Contact {
    val owner: Owner
    var last: Owner?
}

interface Group : Contact

abstract class AbstractContact(private val local: Local) : Contact {
    final override val owner: Local get() = local
    final override var last: Owner? = null
}

abstract class Middle(local: Local) : AbstractContact(local)

abstract class CommonGroup(local: Local) : Middle(local)

class Room(local: Local) : Group, CommonGroup(local)

fun launch(block: () -> String): String = block()

fun Room.inExtension(): String = owner.extra

fun Room.inCapturingLambda(): String = launch { owner.extra }

fun box(): String {
    val room = Room(Local("O"))
    val explicit = room.owner.extra
    val implicit = with(room) { owner.extra }
    val nested = room.run { launch { owner.extra } }
    val reference: (Room) -> Local = Room::owner
    val referenced = reference(room).extra
    room.last = room.owner
    val results = listOf(
        explicit, implicit, nested, referenced, room.inExtension(), room.inCapturingLambda(),
    )
    if (results.any { it != "K" }) return "fail: $results"
    return room.owner.plain + room.inExtension()
}
