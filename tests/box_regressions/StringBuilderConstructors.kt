// Every constructor of `StringBuilder` builds the same builder on each target, including the ones
// the Native runtime lays out itself and whose library bodies write private storage.
fun box(): String {
    val fromText = StringBuilder("text")
    val fromChars = StringBuilder(StringBuilder("chars") as CharSequence)
    val sized = StringBuilder(16)
    val empty = StringBuilder()
    sized.append("sized")
    empty.append('e').append(1).append("mpty")
    fromText.append('!')
    if (fromText.toString() != "text!") return "text: $fromText"
    if (fromChars.toString() != "chars") return "chars: $fromChars"
    if (sized.toString() != "sized") return "sized: $sized"
    if (empty.toString() != "e1mpty") return "empty: $empty"
    if (fromText.length != 5 || fromChars.length != 5 || empty.length != 6) return "length"
    if (fromText.reverse().toString() != "!txet") return "reverse: $fromText"
    return "OK"
}
