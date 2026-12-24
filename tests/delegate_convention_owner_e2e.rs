//! A `provideDelegate` or `getValue` convention declared by a supertype of the delegate's static
//! type is called on that static type, as every inherited member call is, not on the interface
//! that declares it.

use super::common;

const PROVIDE_DELEGATE_ON_A_SUBINTERFACE: &str = "\
import kotlin.properties.ReadOnlyProperty\n\
import kotlin.reflect.KProperty\n\
\n\
interface Declares<T> {\n\
    operator fun provideDelegate(thisRef: Any?, property: KProperty<*>): ReadOnlyProperty<Any?, T>\n\
}\n\
\n\
interface Inherits<T> : Declares<T>\n\
\n\
class Impl<T>(private val value: T) : Inherits<T> {\n\
    override fun provideDelegate(thisRef: Any?, property: KProperty<*>): ReadOnlyProperty<Any?, T> =\n\
        ReadOnlyProperty { _, _ -> value }\n\
}\n\
\n\
fun <T> make(value: T): Inherits<T> = Impl(value)\n\
\n\
class Holder {\n\
    val name by make(\"a\")\n\
}\n\
";

#[test]
fn provide_delegate_is_called_on_the_static_type_of_the_delegate() {
    common::assert_class_code_matches_kotlinc(
        "ProvideDelegateOwner",
        PROVIDE_DELEGATE_ON_A_SUBINTERFACE,
        "Holder",
    );
}

const LIBRARY: &str = "\
package lib\n\
\n\
import kotlin.properties.ReadOnlyProperty\n\
import kotlin.reflect.KProperty\n\
\n\
interface Declares<T> {\n\
    operator fun provideDelegate(thisRef: Any?, property: KProperty<*>): ReadOnlyProperty<Any?, T>\n\
}\n\
\n\
interface Inherits<T> : Declares<T>\n\
\n\
fun <T> make(value: T): Inherits<T> =\n\
    object : Inherits<T> {\n\
        override fun provideDelegate(thisRef: Any?, property: KProperty<*>): ReadOnlyProperty<Any?, T> =\n\
            ReadOnlyProperty { _, _ -> value }\n\
    }\n\
";

const CONSUMER: &str = "\
package app\n\
\n\
import lib.make\n\
\n\
class Holder {\n\
    val name by make(\"a\")\n\
}\n\
";

#[test]
fn a_dependency_provide_delegate_is_called_on_the_static_type_of_the_delegate() {
    let library =
        common::compile_libs_build("DelegateConventionOwnerLibrary", &[("Lib.kt", LIBRARY)])
            .expect("krusty builds the dependency");
    let reference = library
        .reference_out()
        .expect("reference kotlinc builds the dependency")
        .to_path_buf();
    common::assert_classes_identical_to_kotlinc_over_own_libraries(
        "DelegateConventionOwner",
        CONSUMER,
        &["app/Holder"],
        &[reference],
        &[library.krusty_out().to_path_buf()],
    );
}
