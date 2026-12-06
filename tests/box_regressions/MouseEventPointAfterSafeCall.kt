// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: MouseAdapter and MouseEvent are JDK classes. Comparing a safe call on a
// nullable override parameter with a non-null constant smart-casts the parameter, and the true
// branch then reads its members.
fun box(): String {
    val listener = object : java.awt.event.MouseAdapter() {
        override fun mouseMoved(e: java.awt.event.MouseEvent?) {
            val location = e?.point?.location ?: return
            if (location.x != 0) return
        }

        override fun mouseClicked(e: java.awt.event.MouseEvent?) {
            if (e?.button == java.awt.event.MouseEvent.BUTTON1) {
                val location = e.point.location
                if (location.x != 0) return
            }
        }
    }
    listener.mouseClicked(null)
    listener.mouseMoved(null)
    return "OK"
}
