package sample.writes

import setter.Box
import setter.Holder
import setter.counter

fun bump(holder: Holder) {
    holder.mutable = 3
    holder.`mutable` = 4
    counter = holder.fixed
}

fun read(): Int = counter

fun swap(box: Box<String>, next: String): String {
    val previous = box.item
    box.item = next
    return previous
}
