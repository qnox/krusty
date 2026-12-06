interface Location {
    val x: Int
}

interface Point {
    val location: Location
}

interface Click {
    val button: Int
    val point: Point
}

fun box(): String {
    val listener = object {
        fun moved(event: Click?) {
            val location = event?.point?.location ?: return
            if (location.x != 0) return
        }

        fun clicked(event: Click?) {
            if (event?.button == 1) {
                val location = event.point.location
                if (location.x != 0) return
            }
        }
    }
    listener.clicked(null)
    listener.moved(null)
    return "OK"
}
