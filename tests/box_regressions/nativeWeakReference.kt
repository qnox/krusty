// TARGET_BACKEND: NATIVE
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class, kotlin.native.runtime.NativeRuntimeApi::class)

import kotlin.native.ref.WeakReference
import kotlin.native.runtime.GC

class Box(val value: Int)

fun weakToTemporary(): WeakReference<Box> {
    val temporary = Box(7)
    val weak = WeakReference(temporary)
    check(weak.get()?.value == 7)
    return weak
}

fun box(): String {
    val kept = Box(1)
    val keptWeak = WeakReference(kept)
    val cleared = weakToTemporary()
    val explicit = WeakReference(kept)
    explicit.clear()
    GC.collect()
    if (cleared.get() != null) return "a dead referent was not cleared"
    if (keptWeak.get() !== kept) return "a live referent was cleared"
    if (explicit.get() != null) return "a cleared reference answered"
    if (kept.value != 1) return "the referent changed"
    return "OK"
}
