//! `x::class` and `String::class` — a `kotlin.reflect.KClass`.
//!
//! Both forms answer one type descriptor, and which descriptor is the whole of the difference: a
//! literal over a TYPE names it statically, while a literal over a VALUE reads the descriptor the
//! object is wearing. `val x: CharSequence = ""` answers `String::class` for that reason, and a
//! scalar receiver is boxed first so there is a descriptor to read at all — which is also why
//! `(n++)::class` answers `Int::class` and not the class of some primitive that has no object.
//!
//! The object is an ordinary allocation rather than a canonical instance, because Kotlin's `KClass`
//! is equal by the class it stands for and not by identity. The runtime answers `equals` on the
//! descriptor, so `x::class == String::class` is true without a table of canonical instances
//! existing anywhere.

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// `::class`, over a value or over a type.
    pub(super) fn class_literal(
        &mut self,
        literal: u32,
        classifier: Option<Ty>,
        value: Option<u32>,
    ) -> Result<Option<Value>, Unsupported> {
        // A bound literal carries its static type too, and the RUNTIME one wins: that is the whole
        // reason Kotlin lets a program write `x::class` rather than naming the type.
        if let Some(value) = value {
            let object = self.reference(value)?;
            if self.terminated {
                return Ok(None);
            }
            return self.runtime_call("kt_class_of", &[any()], kclass(), &[object]);
        }
        let Some(ty) = classifier else {
            return Err("a class literal naming neither a type nor a value".into());
        };
        // Only a reified declaration's own template — an anonymous object or lambda its body
        // keeps — names its unsubstituted parameter; every executed expansion names the call's
        // type argument. The template fails as kotlinc's direct call of the declaration does.
        if ty.non_null().is_ty_param()
            && self
                .file
                .ir
                .is_reified_template_operation(self.scope, literal, ty.non_null())
        {
            return self.reified_direct_call_failure();
        }
        // `kotlin.Any` has no class descriptor of its own to test against, but the runtime's
        // `kt_type_any` is the class: a reified flow intersection reaches here as `Any::class`.
        let descriptor = match self.file.type_descriptor(ty)? {
            Some(descriptor) => descriptor,
            None if ty.non_null().obj_internal() == Some(krusty::types::wk::any()) => {
                self.file.import_data("kt_type_any")?
            }
            // `Nothing` has no instance, so no type check names it, but `Nothing::class` is a class
            // literal like any other and the runtime's `kt_type_nothing` is its class.
            None if ty.non_null() == Ty::Nothing => self.file.import_data("kt_type_nothing")?,
            None => return Err(declined!("a class literal of `{ty:?}`")),
        };
        let address = self.data_address(descriptor);
        self.runtime_call("kt_class_literal", &[Ty::Long], kclass(), &[address])
    }

    /// `k.simpleName` and `k.qualifiedName`, or `None` when the read is somebody else's.
    ///
    /// The provider authenticated the getter as the platform stdlib's own `KClass` declaration.
    /// Both are read off the descriptor's own Kotlin name, which every type carries because
    /// `toString` already needed it — so no reflection metadata has to exist for either.
    pub(super) fn class_name_accessor(
        &self,
        target: krusty::fir::ExternalPropertyId,
    ) -> Option<&'static str> {
        use krusty::libraries::{ClassNameKind, CompilerIntrinsic};
        let property = self.file.callables.property(target)?;
        let getter = self.file.callables.callable(property.getter)?;
        match getter.compiler_operation()? {
            CompilerIntrinsic::ClassName(ClassNameKind::Simple) => Some("kt_class_simple_name"),
            CompilerIntrinsic::ClassName(ClassNameKind::Qualified) => {
                Some("kt_class_qualified_name")
            }
            _ => None,
        }
    }

    pub(super) fn class_name(
        &mut self,
        symbol: &str,
        receiver: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        self.runtime_call(symbol, &[any()], Ty::nullable(Ty::String), &[object])
    }
}

/// The type a class literal answers with.
pub(super) fn kclass() -> Ty {
    Ty::obj("kotlin/reflect/KClass")
}
