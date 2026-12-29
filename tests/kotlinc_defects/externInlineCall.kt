// CINTEROP: externInline
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)

import fixtures.externinline.getpid

fun box(): String = if (getpid() > 0) "OK" else "fail"
