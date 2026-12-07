package sample.writes

import setter.Holder
import setter.counter

fun bump(holder: Holder) {
    holder.mutable = 3
    holder.`mutable` = 4
    counter = holder.fixed
}

fun read(): Int = counter
