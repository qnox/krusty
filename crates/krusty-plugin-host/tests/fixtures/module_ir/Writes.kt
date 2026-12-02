package sample.writes

import setter.Holder
import setter.counter

fun bump(holder: Holder) {
    holder.mutable = 3
    counter = holder.fixed
}
