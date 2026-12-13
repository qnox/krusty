package setter

var counter: Int = 0

class Holder {
    var mutable: Int = 0
    val fixed: Int = 0
}

class Box<T>(var item: T)
