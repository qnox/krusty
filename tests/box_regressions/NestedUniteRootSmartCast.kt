// A bare `is Element.UniteChild` on an inferred element instantiates that nested class's type
// parameter as the enclosing model's type parameter, so the captured root matches the extension
// that expects `Element.UniteRoot<T>` of the model.

open class Entry(val action: Entry.Action, val commit: String, val subject: String) {
    sealed class Action(val command: String, val isCommit: Boolean) {
        object PICK : KnownAction("pick", true)
        object EDIT : KnownAction("edit", true)
        object DROP : KnownAction("drop", true)
        object REWORD : KnownAction("reword", true)
        class FIXUP : KnownAction("fixup", true)
        object UPDATE_REF : KnownAction("update-ref", false)
    }

    sealed class KnownAction(command: String, isCommit: Boolean) : Action(command, isCommit)
}

class Model<T : Entry>(initialState: List<Element<T>>) {
    private val rows = ElementList(initialState)

    val elements: List<Element<T>>
        get() = rows.elements

    fun exchangeIndices(oldIndex: Int, newIndex: Int) {
        rows.modifyList {
            val elementsToMove: List<Element<T>> = when (val element = rows[oldIndex]) {
                is Element.UniteRoot -> element.uniteGroup
                is Element.Simple -> listOf(element)
                is Element.UniteChild -> {
                    val newElement = removeAndMoveUniteChild(element, Type.NonUnite.KeepCommit.Pick)
                    if (newElement.index == newIndex) {
                        addToUniteGroup(newElement.index, element.root)
                        listOf()
                    } else {
                        listOf(newElement)
                    }
                }
            }
            moveElements(elementsToMove, newIndex)
            addToUniteGroupIfNeeded(elementsToMove)
        }
    }

    private fun MutableElementList<T>.addToUniteGroupIfNeeded(elements: List<Element<T>>) {
        if (elements.isEmpty()) {
            return
        }
        val next = getNextElement(elements.last())
        if (next is Element.UniteChild) {
            val newRoot = next.root
            elements.forEach {
                addToUniteGroup(it.index, newRoot)
            }
        }
    }

    private fun MutableElementList<T>.removeAndMoveUniteChild(child: Element.UniteChild<T>, newType: Type.NonUnite): Element<T> {
        val root = child.root
        val newIndex = root.lastChildIndex()
        val element = Element.Simple(child.index, newType, child.entry)
        changeUniteChild(child, element)
        moveElements(listOf(element), newIndex)
        return element
    }

    private fun getNextElement(element: Element<T>) = (element.index + 1).takeIf { it < rows.size }?.let { rows[it] }

    private fun MutableElementList<T>.addToUniteGroup(index: Int, root: Element.UniteRoot<T>) {
        val element = elements[index]
        val newChildElement = Element.UniteChild(index, element.entry, root)
        root.addChild(newChildElement)
        when (element) {
            is Element.Simple -> changeSimple(element, newChildElement)
            is Element.UniteRoot -> changeUniteRoot(element, newChildElement)
            is Element.UniteChild -> changeUniteChild(element, newChildElement)
        }
    }

    private fun MutableElementList<T>.changeUniteChild(child: Element.UniteChild<T>, newElement: Element<T>) {
        val root = child.root
        root.removeChild(child)
        forceChangeElement(child, newElement)
    }

    private fun MutableElementList<T>.changeUniteRoot(element: Element.UniteRoot<T>, newElement: Element<T>) {
        forceChangeElement(element, newElement)
    }

    private fun MutableElementList<T>.changeSimple(element: Element.Simple<T>, newElement: Element<T>) {
        forceChangeElement(element, newElement)
    }

    private class ElementList<T : Entry>(initialState: List<Element<T>>) {
        private val mutableElementList = MutableElementList(initialState)

        val size = initialState.size

        val elements: List<Element<T>>
            get() = mutableElementList.elements

        operator fun get(index: Int): Element<T> = mutableElementList[index]

        fun modifyList(updateFunction: MutableElementList<T>.() -> Unit) {
            mutableElementList.updateFunction()
        }
    }

    private class MutableElementList<T : Entry>(initialState: List<Element<T>>) {
        private val elementsList = initialState.toMutableList()

        val elements: List<Element<T>>
            get() = elementsList

        operator fun get(index: Int): Element<T> = elementsList[index]

        fun forceChangeElement(element: Element<T>, newElement: Element<T>) {
            elementsList[element.index] = newElement
        }

        fun moveElements(moveGroup: List<Element<T>>, position: Int) {
            if (moveGroup.isEmpty() || position < 0) return
        }
    }

    sealed class Type(val command: Entry.KnownAction) {
        sealed class NonUnite(command: Entry.KnownAction) : Type(command) {
            sealed class KeepCommit(command: Entry.KnownAction) : NonUnite(command) {
                object Pick : KeepCommit(Entry.Action.PICK)
                object Edit : KeepCommit(Entry.Action.EDIT)
                class Reword(val newMessage: String) : KeepCommit(Entry.Action.REWORD)
            }

            object UpdateRef : NonUnite(Entry.Action.UPDATE_REF)
            object Drop : NonUnite(Entry.Action.DROP)
        }

        object Unite : Type(Entry.Action.FIXUP())
    }

    sealed class Element<out T : Entry>(var index: Int, open val type: Type, val entry: T) {
        class Simple<T : Entry>(index: Int, override var type: Type.NonUnite, entry: T) : Element<T>(index, type, entry)

        class UniteRoot<T : Entry>(
            index: Int,
            override var type: Type.NonUnite.KeepCommit,
            entry: T,
        ) : Element<T>(index, type, entry) {
            private val childrenList = mutableListOf<UniteChild<T>>()
            val children: List<UniteChild<T>>
                get() = childrenList

            val uniteGroup: List<Element<T>>
                get() = listOf(this) + childrenList

            fun addChild(child: UniteChild<T>) {
                childrenList.add(child)
            }

            fun lastChildIndex(): Int = childrenList.lastOrNull()?.index ?: index

            fun removeChild(child: UniteChild<T>) {
                childrenList.remove(child)
            }
        }

        class UniteChild<T : Entry>(index: Int, entry: T, val root: UniteRoot<T>) : Element<T>(index, Type.Unite, entry)
    }
}

fun box(): String {
    val note = Entry(Entry.Action.PICK, "abc", "OK")
    val root = Model.Element.UniteRoot(0, Model.Type.NonUnite.KeepCommit.Pick, note)
    val child = Model.Element.UniteChild(1, note, root)
    val model = Model(listOf(root, child))
    model.exchangeIndices(0, 1)
    if (model.elements.size != 2) return "size"
    return "OK"
}
