//! Constructing a value class, which is its underlying value on this target.
//!
//! A value class has no identity, so its construction builds no object. A constructor that runs
//! code (`init` blocks) is called with the argument as the value it runs on, and one that only
//! keeps its argument is not called at all; either way the construction is the argument.

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// The construction of value class `class` through its primary constructor, when it needs no
    /// object: `Ok(None)` for any other construction, and otherwise the instance, which is the
    /// argument at the class's stored type.
    pub(super) fn value_class_construction(
        &mut self,
        class: ClassId,
        constructor: FuncId,
        arguments: &[Value],
        params: &[Ty],
    ) -> Result<Option<Option<Value>>, Unsupported> {
        let on_its_value = self.file.constructs_on_its_value(class);
        let only_stores = self.file.ir.value_constructor_only_stores(class)
            && self
                .file
                .values
                .is_value_class(self.file.ir.classes[class as usize].fq_name);
        if !on_its_value && !only_stores {
            return Ok(None);
        }
        let name = self.file.ir.classes[class as usize].fq_name();
        let field_type = model::field_storage_ty(self.file.values, self.file.ir, class, 0)?;
        let [argument] = arguments[..] else {
            return Err(declined!("a value class construction of `{name}`"));
        };
        let Some(value) = self.convert(argument, Some(params[0]), field_type)? else {
            return Err("a `Unit` value class argument".into());
        };
        if on_its_value {
            // The constructor runs the class's `init` blocks on the value.
            let func_ref = self.func_ref(constructor);
            self.emit_call(func_ref, &[value, argument])?;
        } else {
            // Nothing to run, but what entering the constructor would have initialized still is.
            self.enter_constructor(class)?;
            if let Some(getter) = self.companion_getter(class) {
                let func_ref = self.func_ref(getter);
                self.emit_call(func_ref, &[])?;
            }
        }
        Ok(Some(Some(value)))
    }

    /// The accessor of `class`'s companion, which entering one of its constructors creates.
    fn companion_getter(&self, class: ClassId) -> Option<FuncId> {
        let declaration = &self.file.ir.classes[class as usize];
        if model::is_enum(declaration) {
            return None;
        }
        let companion = self
            .file
            .ir
            .class_id_by_name(declaration.companion_class?)?;
        self.file.classes[companion as usize]
            .singleton
            .map(|(_, getter)| getter)
    }

    /// Whether `receiver` is the unboxed occurrence of the selected value class.
    ///
    /// Common IR keeps both facts needed here: the node shape gives the physical carrier and the
    /// checked logical type says whose carrier it is. A constructor that builds an object is the
    /// deliberate exception: its `this` is a box being filled and `object_type` records that slot
    /// as physical `Any`, so it must continue through object storage even when the checked
    /// expression names the class. A constructor that runs on its value takes it unboxed.
    pub(super) fn unboxed_value_receiver(&self, receiver: u32, classifier: TypeName) -> bool {
        if !self.file.values.is_value_class(classifier) {
            return false;
        }
        if self.physical_type(receiver) == Some(any()) {
            return false;
        }
        self.checked_type(receiver)
            .and_then(|ty| self.file.values.unboxed(ty))
            == Some(classifier)
    }

    /// Whether the store of `value` into field `index` of `receiver` has nowhere to go: a
    /// constructor running on the value it constructs keeps its one stored parameter as that
    /// value, which already is it. The value is still computed, for what evaluating it does.
    pub(super) fn drops_value_field_store(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
        value: u32,
    ) -> Result<bool, Unsupported> {
        let classifier = self.file.ir.classes[class as usize].fq_name;
        if !self.unboxed_value_receiver(receiver, classifier)
            || model::value_field(self.file.ir, class)? != index
        {
            return Ok(false);
        }
        let ty = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
        self.coerce(value, ty)?;
        Ok(true)
    }

    /// The value of the receiver of a member of value class `classifier`. A receiver already
    /// carried as the class's value is the value itself: boxing it to read the value back out of
    /// the box would allocate for nothing.
    pub(super) fn value_receiver_value(
        &mut self,
        receiver: u32,
        classifier: TypeName,
    ) -> Result<Option<Value>, Unsupported> {
        let physical = self.physical_type(receiver);
        if matches!(
            physical.map(|ty| self.carrier(ty)),
            Some(Carrier::Scalar(_, _))
        ) && physical == Some(Ty::obj_name(classifier))
        {
            return self.expression(receiver);
        }
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        self.unbox_value(object, classifier).map(Some)
    }
}
