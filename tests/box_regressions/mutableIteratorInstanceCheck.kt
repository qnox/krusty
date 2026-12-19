// WITH_STDLIB

class Itr : Iterator<String> by ArrayList<String>().iterator()
class MItr : MutableIterator<String> by ArrayList<String>().iterator()
class LItr : ListIterator<String> by ArrayList<String>().listIterator()
class MLItr : MutableListIterator<String> by ArrayList<String>().listIterator()

fun box(): String {
    val itr = Itr() as Any
    val mitr = MItr() as Any
    if (itr is MutableIterator<*>) return "Fail: Itr is MutableIterator"
    if (mitr !is MutableIterator<*>) return "Fail: MItr is not MutableIterator"
    val litr = LItr() as Any
    val mlitr = MLItr() as Any
    if (litr is MutableIterator<*>) return "Fail: LItr is MutableIterator"
    if (litr is MutableListIterator<*>) return "Fail: LItr is MutableListIterator"
    if (mlitr !is MutableListIterator<*>) return "Fail: MLItr is not MutableListIterator"
    if (mlitr !is MutableIterator<*>) return "Fail: MLItr is not MutableIterator"
    if (mlitr !is ListIterator<*>) return "Fail: MLItr is not ListIterator"
    val runtime: Any = ArrayList<String>().iterator()
    if (runtime !is MutableIterator<*>) return "Fail: ArrayList iterator is not MutableIterator"
    val keys: Any = HashMap<String, String>().keys.iterator()
    if (keys !is MutableIterator<*>) return "Fail: HashMap key iterator is not MutableIterator"
    return "OK"
}
