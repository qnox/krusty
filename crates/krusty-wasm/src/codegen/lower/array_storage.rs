//! The Wasm stdlib's view of an array's elements. Each array classifier declares an internal
//! `storage` property holding the `@WasmArrayOf` GC array of its elements (`IntArray.storage:
//! WasmIntArray`), and `wasm_array_copy` copies a range between two such arrays. This target lays
//! arrays out itself, so it answers the property from its own array object and lowers the copy to
//! `array.copy` over that object's storage type.

use krusty::backend::{BackendCompilerIntrinsic, DependencyGetterSignature};
use krusty::types::{type_name, Ty, TypeName};

use super::super::super::encode::HeapType;
use crate::array_objects::{ArrayForm, ElementRead};

use super::*;

pub(in crate::codegen) mod calls;

/// Each array classifier, the storage classifier its `storage` property has, and the element
/// whose array form owns that storage: `Any?` for the reference array.
fn storage_classifiers() -> &'static [(TypeName, TypeName, Ty); 9] {
    static TABLE: std::sync::OnceLock<[(TypeName, TypeName, Ty); 9]> = std::sync::OnceLock::new();
    TABLE.get_or_init(build_storage_classifiers)
}

fn build_storage_classifiers() -> [(TypeName, TypeName, Ty); 9] {
    let any = Ty::nullable(Ty::obj_name(krusty::types::wk::any()));
    [
        ("kotlin/Array", "kotlin/wasm/internal/WasmAnyArray", any),
        (
            "kotlin/BooleanArray",
            "kotlin/wasm/internal/WasmByteArray",
            Ty::Boolean,
        ),
        (
            "kotlin/ByteArray",
            "kotlin/wasm/internal/WasmByteArray",
            Ty::Byte,
        ),
        (
            "kotlin/CharArray",
            "kotlin/wasm/internal/WasmCharArray",
            Ty::Char,
        ),
        (
            "kotlin/ShortArray",
            "kotlin/wasm/internal/WasmShortArray",
            Ty::Short,
        ),
        (
            "kotlin/IntArray",
            "kotlin/wasm/internal/WasmIntArray",
            Ty::Int,
        ),
        (
            "kotlin/LongArray",
            "kotlin/wasm/internal/WasmLongArray",
            Ty::Long,
        ),
        (
            "kotlin/FloatArray",
            "kotlin/wasm/internal/WasmFloatArray",
            Ty::Float,
        ),
        (
            "kotlin/DoubleArray",
            "kotlin/wasm/internal/WasmDoubleArray",
            Ty::Double,
        ),
    ]
    .map(|(array, storage, element)| (type_name(array), type_name(storage), element))
}

/// The element whose array form owns the storage of `array`'s `storage` property, when `result`
/// is that property's declared type.
fn storage_property_element(array: TypeName, name: &str, result: Ty) -> Option<Ty> {
    if name != "storage" {
        return None;
    }
    storage_classifiers()
        .iter()
        .find(|(owner, storage, _)| *owner == array && result == Ty::obj_name(*storage))
        .map(|(_, _, element)| *element)
}

/// The element whose array form's storage a value of `storage` is, as the storage class's own
/// members declare it. A `BooleanArray` keeps its elements in a `WasmByteArray` as well, but that
/// class reads and writes `Byte`s: the stdlib converts between the two.
fn storage_element(storage: Ty) -> Option<Ty> {
    let classifier = storage.obj_internal()?;
    own_storage_element(classifier).filter(|_| storage == Ty::obj_name(classifier))
}

/// The element the members of the storage class `storage` read and write.
fn own_storage_element(storage: TypeName) -> Option<Ty> {
    storage_classifiers()
        .iter()
        .find(|(_, candidate, element)| *candidate == storage && *element != Ty::Boolean)
        .map(|(_, _, element)| *element)
}

/// Whether `result` is the `WasmCharArray` a `String` keeps its UTF-16 code units in, and `name`
/// the `String` property declaring it.
fn is_string_chars_property(owner: TypeName, name: &str, result: Ty) -> bool {
    name == "chars"
        && owner == type_name("kotlin/String")
        && result == Ty::obj_name(type_name("kotlin/wasm/internal/WasmCharArray"))
}

/// Whether this target answers a library body's read of `getter` itself.
pub(in crate::codegen) fn realizes_storage_getter(getter: DependencyGetterSignature<'_>) -> bool {
    getter.parameters.is_empty()
        && (storage_property_element(getter.owner, getter.name, getter.result).is_some()
            || is_string_chars_property(getter.owner, getter.name, getter.result))
}

impl Body<'_> {
    /// The element whose array form owns the storage `target` reads, when it is an array
    /// classifier's `storage` property.
    pub(super) fn array_storage_property(
        &self,
        target: krusty::fir::ExternalPropertyId,
    ) -> Option<Ty> {
        let property = self.callables.property(target)?;
        storage_property_element(property.owner, &property.name, property.result)
    }

    /// Whether `target` is `String.chars`, the array of UTF-16 code units a string keeps.
    pub(super) fn is_string_chars_property(&self, target: krusty::fir::ExternalPropertyId) -> bool {
        self.callables.property(target).is_some_and(|property| {
            is_string_chars_property(property.owner, &property.name, property.result)
        })
    }

    /// `array.storage`: the receiver array object's storage array.
    pub(super) fn array_storage_read(
        &mut self,
        element: Ty,
        receiver: u32,
    ) -> Result<(), Unsupported> {
        let (form, _) = self.array_form(Ty::array(element))?;
        let operand = self
            .type_of(receiver)?
            .ok_or_else(|| "an array storage read without a checked receiver type".to_string())?;
        self.value(receiver, operand)?;
        self.array_storage(form);
        Ok(())
    }

    /// Whether `target` is the authenticated `wasm_array_copy`.
    pub(super) fn is_array_storage_copy(&self, target: krusty::fir::ExternalCallableId) -> bool {
        self.callables.callable(target).is_some_and(|fact| {
            fact.compiler_operation() == Some(BackendCompilerIntrinsic::ArrayStorageCopy)
        })
    }

    /// The form of the array whose storage class is the checked type of `receiver`, and that type
    /// and the element it stores.
    fn array_storage_operand(&mut self, receiver: u32) -> Result<(Ty, ArrayForm, Ty), Unsupported> {
        let storage = self
            .type_of(receiver)?
            .ok_or("an array storage operation without a checked receiver type")?;
        let element = storage_element(storage)
            .ok_or_else(|| format!("an array storage operation on `{}`", describe(storage)))?;
        let (form, stored) = self.array_form(Ty::array(element))?;
        self.value(receiver, storage)?;
        self.code.ref_cast(false, HeapType::Concrete(form.storage));
        Ok((element, form, stored))
    }

    /// `storage.len()`: one `array.len`, which traps on null as kotlinc's instruction does.
    pub(super) fn array_storage_length(&mut self, receiver: u32) -> Result<(), Unsupported> {
        self.array_storage_operand(receiver)?;
        self.code.array_len();
        Ok(())
    }

    /// `storage.get(index)`: one `array.get` of the form's element read, which traps outside the
    /// array.
    pub(super) fn array_storage_get(
        &mut self,
        receiver: u32,
        index: u32,
    ) -> Result<(), Unsupported> {
        let (element, form, stored) = self.array_storage_operand(receiver)?;
        self.value(index, Ty::Int)?;
        match form.read {
            ElementRead::Plain => self.code.array_get(form.storage),
            ElementRead::Signed => self.code.array_get_s(form.storage),
            ElementRead::Unsigned => self.code.array_get_u(form.storage),
        };
        self.coerce_emitted_value(stored, element)
    }

    /// `storage.set(index, value)`: one `array.set`.
    pub(super) fn array_storage_set(
        &mut self,
        receiver: u32,
        index: u32,
        value: u32,
    ) -> Result<(), Unsupported> {
        let (_, form, stored) = self.array_storage_operand(receiver)?;
        self.value(index, Ty::Int)?;
        self.value(value, stored)?;
        self.code.array_set(form.storage);
        Ok(())
    }

    /// `WasmCharArray(size)` and its siblings: a GC array class's own constructor, one
    /// `array.new_default` of the storage the class names. `None` when `internal` is no array
    /// storage class.
    pub(super) fn array_storage_construction(
        &mut self,
        internal: TypeName,
        args: &[u32],
    ) -> Option<Result<(), Unsupported>> {
        let element = own_storage_element(internal)?;
        let [size] = args else {
            return Some(Err("an array storage construction without its size".into()));
        };
        Some((|| {
            let (form, _) = self.array_form(Ty::array(element))?;
            self.value(*size, Ty::Int)?;
            self.code.array_new_default(form.storage);
            Ok(())
        })())
    }

    /// `chars.createString()`: the string over the array's code units. This target's string is
    /// the struct over its `$chars` array, so the units are wrapped, not copied; the stdlib copies
    /// before it asks.
    pub(super) fn string_from_char_storage(&mut self, chars: u32) -> Result<(), Unsupported> {
        self.value(chars, Ty::obj("kotlin/wasm/internal/WasmCharArray"))?;
        self.code
            .ref_cast(false, HeapType::Concrete(self.runtime.chars))
            .struct_new(self.runtime.string);
        Ok(())
    }

    /// `string.getChars()`: the string's own code units, as the stdlib's `String` answers them.
    pub(super) fn string_char_storage(&mut self, string: u32) -> Result<(), Unsupported> {
        self.value(string, Ty::String)?;
        self.code.struct_get(self.runtime.string, 0);
        Ok(())
    }

    /// `wasm_array_copy<T>(destination, destinationIndex, source, sourceIndex, length)`: one
    /// `array.copy` over the storage type of `T`, which traps on a null array or a range outside
    /// either, as kotlinc's instruction does.
    pub(super) fn array_storage_copy(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        substitutions: &[krusty::ir::IrCheckedSubstitution],
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let [destination, destination_index, source, source_index, length] = args else {
            return Err("an authenticated array copy with malformed operands".into());
        };
        let storage = substitutions
            .iter()
            .find(|substitution| {
                matches!(
                    substitution.parameter,
                    krusty::fir::FirTypeParameterRef::External { callable, ordinal: 0 }
                        if callable == target
                )
            })
            .ok_or("an array copy without its checked type argument")?
            .value;
        let element = storage_element(storage)
            .ok_or_else(|| format!("an array copy of `{}`", describe(storage)))?;
        let (form, _) = self.array_form(Ty::array(element))?;
        for (array, index) in [(*destination, *destination_index), (*source, *source_index)] {
            self.value(array, storage)?;
            self.code.ref_cast(false, HeapType::Concrete(form.storage));
            self.value(index, Ty::Int)?;
        }
        self.value(*length, Ty::Int)?;
        self.code.array_copy(form.storage, form.storage);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn getter<'a>(owner: &str, name: &'a str, result: &str) -> DependencyGetterSignature<'a> {
        DependencyGetterSignature {
            owner: type_name(owner),
            name,
            parameters: &[],
            result: Ty::obj(result),
            value_declaration: None,
        }
    }

    #[test]
    fn only_an_array_classifiers_own_storage_property_is_realized() {
        for (array, storage, _) in storage_classifiers().iter().copied() {
            assert!(realizes_storage_getter(DependencyGetterSignature {
                owner: array,
                name: "storage",
                parameters: &[],
                result: Ty::obj_name(storage),
                value_declaration: None,
            }));
        }
        let int_storage = "kotlin/wasm/internal/WasmIntArray";
        assert!(!realizes_storage_getter(getter(
            "kotlin/LongArray",
            "storage",
            int_storage
        )));
        assert!(!realizes_storage_getter(getter(
            "kotlin/IntArray",
            "size",
            int_storage
        )));
        assert!(!realizes_storage_getter(getter(
            "spoof/IntArray",
            "storage",
            int_storage
        )));
        assert!(!realizes_storage_getter(DependencyGetterSignature {
            parameters: &[Ty::Int],
            ..getter("kotlin/IntArray", "storage", int_storage)
        }));
        assert!(!realizes_storage_getter(DependencyGetterSignature {
            result: Ty::nullable(Ty::obj(int_storage)),
            ..getter("kotlin/IntArray", "storage", int_storage)
        }));
    }

    #[test]
    fn only_a_strings_own_chars_property_is_realized() {
        let chars = "kotlin/wasm/internal/WasmCharArray";
        assert!(realizes_storage_getter(getter(
            "kotlin/String",
            "chars",
            chars
        )));
        assert!(!realizes_storage_getter(getter(
            "spoof/String",
            "chars",
            chars
        )));
        assert!(!realizes_storage_getter(getter(
            "kotlin/String",
            "length",
            chars
        )));
        assert!(!realizes_storage_getter(getter(
            "kotlin/String",
            "chars",
            "kotlin/wasm/internal/WasmIntArray"
        )));
    }

    #[test]
    fn a_byte_storage_class_reads_and_writes_bytes_whichever_array_it_backs() {
        let bytes = Ty::obj("kotlin/wasm/internal/WasmByteArray");
        assert_eq!(storage_element(bytes), Some(Ty::Byte));
        assert_eq!(
            own_storage_element(type_name("kotlin/wasm/internal/WasmByteArray")),
            Some(Ty::Byte)
        );
        // The `storage` property of each array class still names its own element.
        assert_eq!(
            storage_property_element(type_name("kotlin/BooleanArray"), "storage", bytes),
            Some(Ty::Boolean)
        );
        assert_eq!(
            storage_property_element(type_name("kotlin/ByteArray"), "storage", bytes),
            Some(Ty::Byte)
        );
    }

    #[test]
    fn a_copy_names_its_storage_by_the_exact_storage_classifier() {
        assert_eq!(
            storage_element(Ty::obj("kotlin/wasm/internal/WasmAnyArray")),
            Some(Ty::nullable(Ty::obj_name(krusty::types::wk::any())))
        );
        assert_eq!(
            storage_element(Ty::obj("kotlin/wasm/internal/WasmCharArray")),
            Some(Ty::Char)
        );
        assert_eq!(
            storage_element(Ty::nullable(Ty::obj("kotlin/wasm/internal/WasmIntArray"))),
            None
        );
        assert_eq!(storage_element(Ty::obj("kotlin/IntArray")), None);
    }
}
