//! Value-class representation of checked call results.
//!
//! Providers attach the selected declaration and logical result to the call, and the JVM
//! `call_result_boundaries` pass records each relevant generic result-slot boundary and its physical
//! result before value-class lowering. This module consumes those facts in precedence order. It
//! neither looks up a callable nor infers semantics from an owner/member name.

use super::{desc, erase, repr_of_ty, Repr, Under};
use crate::inherited_parameters::InheritedParameters;
use krusty::fx_hash::HashMap;
use krusty::ir::{Callee, ExprId, IrExpr, IrFile};
use krusty::types::{Ty, TyKind, TypeName};

/// The per-expression type facts lowering hands the representation analysis. They always travel
/// together, and none alone can classify a value-class result: `logical` says WHICH value class a
/// coerced read has after substitution, `declared` says whether the callee RETURNS one by declaration
/// (so the physical result is its erased carrier) rather than merely producing one out of a generic
/// slot (where it is a box). `List<TokenBox>.get` and `A.create(): A<String>` agree on the
/// first and differ only on the second. `property_declarations` is the same split for a property:
/// a same-file `val result: Result<T>` is declared as that value class and stores its carrier, while
/// `Box<T>.value` is declared as `T` and, once `T = Result<Boolean>`, occupies an erased slot as a box.
/// `joins` is the JVM merge type each exhaustive `when` was realized with: the representation every
/// branch value is adapted to before the join, whatever the branch produced.
#[derive(Clone, Copy)]
pub(super) struct CallTypes<'a> {
    logical: &'a krusty::ir::IrNodeTypeColumn,
    declared: &'a HashMap<u32, Ty>,
    property_declarations: &'a HashMap<u32, Ty>,
    statics: &'a [krusty::ir::IrStatic],
    joins: &'a HashMap<u32, Ty>,
    constructions: &'a krusty::ir::IrFile,
    inherited_parameters: Option<&'a InheritedParameters>,
}

impl<'a> CallTypes<'a> {
    /// Whether a value use of `id` always transfers control, so it never reaches the merge it is a
    /// branch of.
    pub(super) fn never_completes(&self, id: u32) -> bool {
        self.constructions.expr_diverges_by(id, &|_, _| false)
    }

    pub(super) fn of(ir: &'a IrFile) -> Self {
        CallTypes {
            logical: ir.node_types(),
            declared: &ir.call_declared_ret,
            property_declarations: &ir.property_declaration_types,
            statics: &ir.statics,
            joins: &ir.whens.exhaustive,
            constructions: ir,
            inherited_parameters: None,
        }
    }

    /// These types where the values passed to a generic class's member have the type it is
    /// inherited at.
    pub(super) fn passing(self, inherited_parameters: &'a InheritedParameters) -> Self {
        CallTypes {
            inherited_parameters: Some(inherited_parameters),
            ..self
        }
    }

    /// The type the value `id` is adapted to where it is passed to `parameter`: the one the class it
    /// is passed through inherits the parameter at, when that is a value class whose carrier has
    /// the parameter's own JVM type, else the declared one.
    pub(super) fn passed_parameter(&self, id: u32, parameter: Ty, under: &Under) -> Ty {
        self.inherited_parameters
            .and_then(|inherited| inherited.of(id))
            .filter(|inherited| {
                matches!(repr_of_ty(inherited, under), Repr::Unboxed(_))
                    && desc(&erase(inherited, under)) == desc(&erase(&parameter, under))
            })
            .unwrap_or(parameter)
    }

    /// Whether `id` is a suspend call that hands its value class over as the box.
    pub(super) fn hands_over_box(&self, id: u32) -> bool {
        matches!(
            self.constructions.value_class_suspend_calls.get(&id),
            Some(krusty::ir::IrValueClassSuspendResult::Boxed { .. })
        )
    }

    /// The realized JVM merge type of the exhaustive `when` at `id`, if it is one.
    pub(super) fn join_result(&self, id: u32) -> Option<Ty> {
        self.joins.get(&id).copied()
    }

    /// A same-file property declared as value class `X` whose representation is the unboxed
    /// carrier. An erased `Object` physical stamp on that read is the carrier (`kotlin.Result`),
    /// not the box a generic type-parameter slot would hold.
    pub(super) fn unboxed_declared_property(&self, id: u32, under: &Under) -> Option<Ty> {
        let declared = self.property_declarations.get(&id).copied()?;
        let classifier = declared.non_null().obj_internal()?;
        matches!(repr_of_ty(&declared, under), Repr::Unboxed(found) if found == classifier)
            .then_some(declared)
    }

    /// The value class a static's storage was realized over, so `getstatic` yields the CARRIER and
    /// not a box. `None` ⇒ this static keeps the boxed convention, or holds no value class at all.
    pub(super) fn erased_static_value_class(&self, index: u32) -> Option<TypeName> {
        self.statics
            .get(index as usize)?
            .erased_declared_ty?
            .non_null()
            .obj_internal()
    }

    /// Whether the lowering recorded the call at `id` as a value-class construction.
    pub(super) fn is_value_construction(&self, id: ExprId) -> bool {
        self.constructions.erased_value_construction(id).is_some()
    }

    /// Whether the value `expression` (the node at `id`) produces is non-null by its declaration:
    /// a call whose callee declares a non-null result, or a read of a static realized over a value
    /// class's carrier and declared non-null. `var s: S` reads a carrier that is always a value,
    /// while `var s: S?` erased to the same carrier may hold null.
    pub(super) fn declared_non_null(&self, id: u32, expression: &IrExpr, under: &Under) -> bool {
        if let IrExpr::GetStatic(index) = expression {
            let declared = self
                .statics
                .get(*index as usize)
                .and_then(|s| s.erased_declared_ty);
            if declared.is_some_and(|declared| !declared.is_nullable()) {
                return true;
            }
        }
        matches!(
            self.declared_result(id, under).map(Ty::kind),
            Some(TyKind::Obj(..))
        )
    }

    pub(super) fn get(&self, id: &u32) -> Option<Ty> {
        self.logical.logical(*id)
    }

    /// The value class this call returns BY DECLARATION — so its physical result is already the erased
    /// carrier and must not be unboxed again. `None` when the callee declares no class return, or
    /// declares one that is not a value class here.
    pub(super) fn declared_value_class(&self, id: u32, under: &Under) -> Option<TypeName> {
        self.declared_result(id, under)?
            .non_null()
            .obj_internal()
            .filter(|fq| under.contains_key(fq))
    }

    /// The call's declared result as the JVM realizes it. A type parameter whose erased upper bound
    /// is a value class is declared as that value class (`T : X?` returns what `X?` returns); any
    /// other type parameter stays generic.
    ///
    /// A construction that omitted defaulted arguments calls the class's own `constructor-impl`,
    /// which declares the carrier's type: the result is the constructed class, not a carrier that
    /// is itself a value class (`Level(val id: Id = ..)` constructs a `Level`, not an `Id`).
    pub(super) fn declared_result(&self, id: u32, under: &Under) -> Option<Ty> {
        if let Some(class) = self.constructions.erased_value_construction(id) {
            return Some(Ty::obj_name(class));
        }
        self.declared
            .get(&id)
            .map(|declared| super::member_names::value_class_bound_occurrence(*declared, under))
    }
}

pub(super) fn representation(
    id: ExprId,
    callee: &Callee,
    under: &Under,
    types: CallTypes<'_>,
    physical: &krusty::ir::IrNodeTypeColumn,
) -> Repr {
    // A callee that returns a value class BY DECLARATION hands back its erased CARRIER: that is the
    // whole classpath value-class return ABI (`fun make(): K` -> `make-<hash>(): String`), whatever
    // the underlying erases to. This checked identity distinguishes `A.create(): A<String>` from
    // `List<TokenBox>.get`: both have an `Object` descriptor, but the latter declares bare `E`.
    if let Some(declared) = types.declared_value_class(id, under) {
        return Repr::Unboxed(declared);
    }
    let Some(logical) = types.get(&id) else {
        return Repr::NotVc;
    };
    let Some(value_class) = logical
        .non_null()
        .obj_internal()
        .filter(|classifier| under.contains_key(classifier))
    else {
        return Repr::NotVc;
    };

    // The carrier-aware JVM boundary records the erased slot for a declaration whose result is a
    // bare type parameter (`Iterator<X>.next`, `List<X>.get`). Once a value-class declaration itself
    // has been excluded above, that generic slot holds the BOX. Its descriptor may equal the
    // carrier's descriptor, so this recorded representation fact decides before comparison.
    if physical
        .physical(id)
        .is_some_and(|physical| physical.is_erased_top())
    {
        return Repr::Boxed(value_class);
    }

    let physical_descriptor = match callee {
        Callee::Virtual {
            params: Some((_, result)),
            ..
        } => Some(desc(result)),
        Callee::Static { descriptor, .. }
        | Callee::Virtual { descriptor, .. }
        | Callee::Special { descriptor, .. } => descriptor.rsplit(')').next().map(str::to_string),
        _ => None,
    };
    // A producer with no JVM descriptor can still record that its result is this value class's
    // carrier (a primitive-array allocation is `newarray`, not a method). Absent that record, a
    // missing descriptor does not select the carrier: the result stays the box.
    if physical_descriptor.is_none()
        && physical
            .physical(id)
            .is_some_and(|recorded| recorded.non_null() == under[&value_class].non_null())
    {
        return repr_of_ty(&logical, under);
    }
    let carrier_descriptor = desc(&erase(&under[&value_class], under));
    if physical_descriptor.as_deref() == Some(carrier_descriptor.as_str()) {
        repr_of_ty(&logical, under)
    } else {
        Repr::Boxed(value_class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{Callee, IrIntrinsic};

    #[test]
    fn a_missing_descriptor_selects_the_carrier_only_when_that_result_was_recorded() {
        let value_class = krusty::types::type_name("kotlin/UIntArray");
        let carrier = Ty::obj("kotlin/IntArray");
        let mut under = Under::default();
        under.insert(value_class, carrier);
        let mut logical = krusty::ir::IrFile::default();
        logical.set_logical_type(0, Ty::obj_name(value_class));
        let declared = HashMap::default();
        let callee = Callee::Intrinsic {
            operation: IrIntrinsic::PrimitiveArrayNew { element: Ty::UInt },
            ret: Ty::obj_name(value_class),
        };
        let types = CallTypes {
            logical: logical.node_types(),
            declared: &declared,
            property_declarations: &declared,
            statics: &[],
            joins: &declared,
            constructions: &logical,
            inherited_parameters: None,
        };
        let absent = krusty::ir::IrFile::default();
        assert!(matches!(
            representation(0, &callee, &under, types, absent.node_types()),
            Repr::Boxed(classifier) if classifier == value_class
        ));
        let mut recorded = krusty::ir::IrFile::default();
        recorded.set_physical_type(0, carrier);
        assert!(matches!(
            representation(0, &callee, &under, types, recorded.node_types()),
            Repr::Unboxed(classifier) if classifier == value_class
        ));
    }
}
