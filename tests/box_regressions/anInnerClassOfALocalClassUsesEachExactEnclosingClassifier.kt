
class CaptureTree {
    val root = 1
    fun total(): Int {
        class CaptureBranch {
            val branch = 2
            inner class CaptureLeaf {
                val leaf = 3
                fun total() = this@CaptureTree.root + this@CaptureBranch.branch + this.leaf
            }
        }
        return CaptureBranch().CaptureLeaf().total()
    }
}
fun box(): String = if (CaptureTree().total() == 6) "OK" else "wrong enclosing receiver"
