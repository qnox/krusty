// `receiver?.member[index]` where nothing but the safe call itself proves the receiver non-null.
class Shelf(val counts: IntArray, val names: MutableList<String>)

class Room(var shelf: Shelf?)

var visits = 0
val stored = Shelf(intArrayOf(1, 2), mutableListOf("a", "b"))

fun find(present: Boolean): Shelf? {
    visits++
    return if (present) stored else null
}

fun countAt(present: Boolean, index: Int) = find(present)?.counts[index]
fun nameAt(room: Room, index: Int) = room.shelf?.names[index]
fun lengthAt(index: Int) = find(true)?.names[index]?.length

fun addCount(present: Boolean, index: Int) {
    find(present)?.counts[index] += 5
}

fun addName(present: Boolean, index: Int) {
    find(present)?.names[index] += "!"
}

fun addRoom(room: Room) {
    room.shelf?.counts[1] *= 3
}

fun nextCount(index: Int) = find(true)?.counts[index]++
fun nextCountFirst(index: Int) = ++find(true)?.counts[index]

fun box(): String {
    if (countAt(true, 0) != 1 || countAt(false, 0) != null) return "read"
    addCount(true, 0)
    addCount(false, 0)
    if (stored.counts[0] != 6) return "count ${stored.counts[0]}"
    addName(true, 1)
    addName(false, 1)
    if (nameAt(Room(stored), 1) != "b!" || nameAt(Room(null), 1) != null) return "name"
    if (lengthAt(1) != 2) return "length"
    addRoom(Room(stored))
    addRoom(Room(null))
    if (stored.counts[1] != 6) return "room ${stored.counts[1]}"
    if (nextCount(1) != 6 || stored.counts[1] != 7) return "next ${stored.counts[1]}"
    if (nextCountFirst(1) != 8 || stored.counts[1] != 8) return "next first ${stored.counts[1]}"
    return if (visits == 9) "OK" else "visits $visits"
}
