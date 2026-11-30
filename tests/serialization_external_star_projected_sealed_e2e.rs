//! A `@Serializable` class property whose type is a generic sealed type another file of the module
//! declares, with a star projection (`Level<*>`). A star projection names no type to serialize, so
//! kotlinc's plugin hands the sealed type's companion `serializer(…)` a `UnitSerializer` for it,
//! as it does for the same sealed type declared in the file. krusty looked for a serializer of the
//! star's bound (`Any`) and rejected the whole file ("not yet supported by the IR backend").
//!
//! PLATFORM-SPECIFIC: krusty's serialization plugin builds JVM runtime calls against the ABI of
//! `kotlinx-serialization-core-jvm`, and no box lane provides a serialization runtime KLIB, so
//! this program runs here and not from `tests/box_regressions/`.
use super::serialization_test_support::both_compilers_box_files;

const DECLARATIONS: &str = "import kotlinx.serialization.Serializable\n\
    \n\
    @Serializable\n\
    sealed interface Level<T : Any> { val label: String }\n\
    @Serializable\n\
    class Low(override val label: String = \"low\") : Level<Int>\n\
    \n\
    @Serializable\n\
    sealed class Kind<T>(val weight: Int = 1)\n\
    @Serializable\n\
    class Small : Kind<Int>()\n";

const MAIN: &str = "import kotlinx.serialization.Serializable\n\
    import kotlinx.serialization.json.Json\n\
    \n\
    @Serializable\n\
    data class Holder(val level: Level<*>, val kind: Kind<*>)\n\
    \n\
    fun box(): String {\n\
    \x20   val text = Json.encodeToString(Holder.serializer(), Holder(Low(), Small()))\n\
    \x20   val back = Json.decodeFromString(Holder.serializer(), text)\n\
    \x20   return text + \" | \" + (back.level as Low).label + \" | \" + (back.kind as Small).weight\n\
    }\n";

#[test]
fn a_star_projected_sealed_element_of_a_sibling_file_serializes_like_kotlinc() {
    let outcome = both_compilers_box_files(
        &[("Declarations.kt", DECLARATIONS), ("Main.kt", MAIN)],
        "external_star_sealed",
    );
    assert_eq!(
        outcome,
        "{\"level\":{\"type\":\"Low\"},\"kind\":{\"type\":\"Small\"}} | low | 1"
    );
}
