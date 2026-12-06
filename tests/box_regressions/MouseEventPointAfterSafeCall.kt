// TARGET_BACKEND: JVM
// FULL_JDK
// REASON: red code (diagnostic fixture)
// PLATFORM-SPECIFIC: MouseAdapter and MouseEvent are JDK classes. Comparing a safe call on a
// nullable override parameter with a non-null constant smart-casts the parameter, and the true
// branch then reads its members. The sibling file is the unresolved interface delegation that
// used to skip spelling publication for every declaration in the module.
// FILE: Mouse.kt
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

        fun label(vararg values: String): String {
            val first: String = values[0]
            return first
        }
    }
    listener.mouseClicked(null)
    listener.mouseMoved(null)
    return listener.label("ok")
}
// FILE: Delegate.kt
private interface BridgeIndicatorBase : ProgressIndicatorEx{
  var reporter:  RawProgressReporter
}

private class BridgeIndicator(val coroutineContext: CoroutineContext, private val isModalFlag: Boolean) : BridgeIndicatorBase by BridgeIndicatorEx(coroutineContext) {

  override fun getModalityState(): ModalityState = coroutineContext.contextModality() ?: ModalityState.nonModal()

  override fun isModal(): Boolean {
    return isModalFlag
  }
}
