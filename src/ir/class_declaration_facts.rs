//! Declaration facts a file records about its classes: synthetic and deprecated marks, constructor
//! defaults, generic and field signatures. Lowering records them once; backends read them by class.

use super::{ClassId, ExprId, IrClass, IrExpr, IrFile, IrGenericSig, IrTypeParameter};
use crate::diag::Span;
use crate::kt_string::KtString;
use crate::types::{Ty, TyKind, TypeName};

/// The Kotlin visibility a plugin gives a class it generates without a declaration. No declaration
/// record describes the class, so its synthetic-class `@Metadata` records this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrDeclarationlessVisibility {
    /// A file-level class of the module, such as Compose's `ComposableSingletons$<File>Kt`.
    Internal,
    /// A class local to a declaration's body or initializer, such as Parcelize's `Creator`.
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClassDiagnosticSpans {
    declaration: Span,
    name: Span,
    primary_constructor: Option<Span>,
}

impl IrFile {
    /// Whether this release publishes the serializer's property order for sealed classes.
    pub(crate) fn publishes_sealed_serialization_property_order(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::SerializationMetadataIncludesSealedPropertyOrder)
    }

    /// Every function with its exact source declaration name, in declaration order.
    pub fn source_named_functions(&self) -> impl Iterator<Item = (crate::ir::FunId, &String)> {
        self.function_facts
            .iter()
            .filter_map(|(function, facts)| Some((function, facts.source_name.as_ref()?)))
    }

    /// Every function whose declared types spell a `typealias`, in declaration order.
    pub fn declared_spelling_functions(
        &self,
    ) -> impl Iterator<Item = (crate::ir::FunId, &crate::spelling::DeclaredSpellings)> {
        self.function_facts
            .iter()
            .filter_map(|(function, facts)| Some((function, facts.declared_spellings.as_ref()?)))
    }

    /// Whether atomicfu rejects atomic function and constructor parameter types.
    pub fn atomicfu_checks_value_parameters(&self) -> bool {
        !self
            .reference
            .has(crate::kotlin_version::Quirk::AtomicfuAllowsAtomicValueParameters)
    }

    /// Whether a constant operation whose floating result is NaN folds to that constant, as
    /// kotlinc before 2.5 does ([`crate::kotlin_version::Quirk::NanResultFoldedToConstant`]).
    pub fn folds_nan_results(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::NanResultFoldedToConstant)
    }

    /// Whether the IR constant folder folds `Char.code` of a constant, as kotlinc before 2.5 does
    /// ([`crate::kotlin_version::Quirk::CharCodeOfConstantIsFolded`]).
    pub fn folds_inlined_conversions(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::CharCodeOfConstantIsFolded)
    }

    /// Whether the IR constant folder folds a numeric `inc`, `dec` or conversion step of a constant
    /// ([`crate::kotlin_version::Quirk::NumericStepCallsAreFolded`]).
    pub(crate) fn folds_numeric_steps(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::NumericStepCallsAreFolded)
    }

    /// Whether the body constant evaluator folds string templates over `null` and trailing-`null`
    /// concatenations as operands of enclosing comparisons
    /// ([`crate::kotlin_version::Quirk::TemplateAndTrailingNullStringsFold`]).
    pub(crate) fn folds_template_and_trailing_null_strings(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::TemplateAndTrailingNullStringsFold)
    }

    /// Whether unbound callable references can move into parameter order with stable operands.
    pub(crate) fn moves_unbound_callable_references_when_reordering(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::NamedArgumentsMoveUnboundCallableReferences)
    }

    /// Whether atomicfu checks every enclosing classifier when it checks a property's visibility.
    pub(crate) fn atomicfu_checks_effective_property_visibility(&self) -> bool {
        self.reference
            .has(crate::kotlin_version::Quirk::AtomicfuChecksEffectivePropertyVisibility)
    }

    /// The in-IR (same-file) `ClassId` for `internal`, or `None` when the name is an external/other-module
    /// class not compiled in this file. The bridge from the unified [`IrExpr::New`]'s owner name back to a
    /// `ClassId` for consumers that need the in-IR class (emit, function/property-reference detection).
    pub fn class_id_by_name(&self, internal: TypeName) -> Option<ClassId> {
        self.classes
            .iter()
            .position(|c| c.fq_name == internal)
            .map(|i| i as ClassId)
    }

    /// Record that `function` is a method of `class`. Specialization copies this edge instead of
    /// scanning every class method list to rediscover it.
    pub fn note_class_method(&mut self, class: u32, function: super::FunId) {
        self.class_method_owners
            .entry(function)
            .or_default()
            .push(class);
    }

    /// Insert into or reorder a class's method list, keeping every `IrExpr::MethodCall` on the class
    /// bound to the function it selected. A call names its method by position, so a pass that moves
    /// methods after calls exist goes through here; removal is [`Self::detach_class_method`].
    pub fn rearrange_class_methods(
        &mut self,
        class: ClassId,
        rearrange: impl FnOnce(&mut Vec<super::FunId>),
    ) {
        let methods = &mut self.classes[class as usize].methods;
        let before = methods.clone();
        rearrange(methods);
        if methods.starts_with(&before) {
            return;
        }
        let positions: Vec<u32> = before
            .iter()
            .map(|function| {
                let position = methods.iter().position(|method| method == function);
                position.expect("a rearranged class keeps every method") as u32
            })
            .collect();
        for expr in &mut self.exprs {
            if let IrExpr::MethodCall {
                class: called,
                index,
                ..
            } = expr
            {
                if *called == class {
                    *index = positions[*index as usize];
                }
            }
        }
    }

    /// Detach `function` from every class method list that owns it and shift later
    /// `IrExpr::MethodCall` indices on each affected class so existing calls stay bound.
    pub fn detach_class_method(&mut self, function: super::FunId) {
        let mut removed = Vec::new();
        for (class_idx, class) in self.classes.iter_mut().enumerate() {
            let Some(class_id) = ClassId::try_from(class_idx).ok() else {
                continue;
            };
            let mut pos = 0u32;
            class.methods.retain(|&method| {
                let keep = method != function;
                if !keep {
                    removed.push((class_id, pos));
                }
                pos += 1;
                keep
            });
        }
        if removed.is_empty() {
            return;
        }
        self.class_method_owners.remove(&function);
        for expr in &mut self.exprs {
            let IrExpr::MethodCall { class, index, .. } = expr else {
                continue;
            };
            let original = *index;
            debug_assert!(
                !removed.contains(&(*class, original)),
                "detached method {function} from class {class} at index {original} while a MethodCall still targeted it"
            );
            let shift = removed
                .iter()
                .filter(|&&(removed_class, removed_pos)| {
                    removed_class == *class && original > removed_pos
                })
                .count() as u32;
            *index = original - shift;
        }
    }

    pub(crate) fn record_class_source_qualified_name(
        &mut self,
        class: ClassId,
        name: impl Into<String>,
    ) {
        assert!(
            self.class_source_qualified_names
                .insert(class, KtString::from(name.into()))
                .is_none(),
            "a source classifier has one qualified declaration name"
        );
    }

    pub(crate) fn class_source_qualified_name(&self, class: ClassId) -> Option<KtString> {
        self.class_source_qualified_names.get(&class).cloned()
    }

    pub fn record_class_source_order(&mut self, class: ClassId, source_order: u32) {
        assert!(
            self.class_source_orders
                .insert(class, source_order)
                .is_none(),
            "a source classifier has one stable declaration order"
        );
    }

    pub fn class_source_order(&self, class: ClassId) -> Option<u32> {
        self.class_source_orders.get(&class).copied()
    }

    pub(crate) fn record_class_diagnostic_spans(
        &mut self,
        class: ClassId,
        declaration: Span,
        name: Span,
        primary_constructor: Option<Span>,
    ) {
        let spans = ClassDiagnosticSpans {
            declaration,
            name,
            primary_constructor,
        };
        if let Some(recorded) = self.class_diagnostic_spans.get(&class) {
            assert_eq!(
                *recorded, spans,
                "a source classifier has one set of exact diagnostic spans"
            );
        } else {
            self.class_diagnostic_spans.insert(class, spans);
        }
    }

    pub fn class_diagnostic_span(&self, class: ClassId) -> Option<Span> {
        self.class_diagnostic_spans
            .get(&class)
            .map(|spans| spans.declaration)
    }

    pub fn primary_constructor_diagnostic_span(&self, class: ClassId) -> Option<Span> {
        self.class_diagnostic_spans.get(&class)?.primary_constructor
    }

    pub fn class_name_span(&self, class: ClassId) -> Option<Span> {
        self.class_diagnostic_spans
            .get(&class)
            .map(|spans| spans.name)
    }

    /// Whether an override edge names `function` as the implementation. An inline-only member that
    /// overrides something keeps its table entry, so the member it overrides is never reached
    /// through an abstract slot: emitting no body for it is declined where that body is needed.
    fn overrides_a_member(&self, function: super::FunId) -> bool {
        self.function_overrides
            .values()
            .flatten()
            .any(|edge| self.edge_implements(edge, function))
    }

    /// Whether `function` has an implementation a table slot can name: a body, or the entry a
    /// runtime-bound member (`@GCUnsafeCall`) is realized by. Any other bodyless member is abstract.
    /// An inline-only declaration keeps its body as the template each call expands, and no target
    /// emits a function for it, so a table has nothing to name there either.
    pub(crate) fn has_implementation(&self, function: super::FunId) -> bool {
        (self.functions[function as usize].body.is_some()
            && (!self.inline_only_fns.contains(&function) || self.overrides_a_member(function)))
            || matches!(
                self.runtime_bindings.get(&function),
                Some(super::RuntimeBinding::Entry(_))
            )
    }

    /// The class and method index of `function` when it is a method of an open class, which a
    /// subclass may override, so a call reaches it through the class's dispatch table.
    pub(crate) fn overridable_method(
        &self,
        function: super::FunId,
    ) -> Option<(super::ClassId, u32)> {
        let (class, index) = self.method_slot(function)?;
        let declaration = &self.classes[class as usize];
        // An inline member is final, whatever its class: a call expands its body and dispatches
        // through no slot.
        if !(declaration.is_open || declaration.is_abstract)
            || self.method_visibility(function) == crate::types::Visibility::Private
            || self.inline_only_fns.contains(&function)
        {
            return None;
        }
        Some((class, index))
    }

    /// Whether `class` is final by declaration, so that no class anywhere extends it: it is not
    /// `open`, `abstract` or `sealed`, not an interface, and not an enum one of whose entries has
    /// a body, which is a subclass of it that the enum's own file declares.
    pub fn class_admits_no_subclass(&self, class: super::ClassId) -> bool {
        let declaration = &self.classes[class as usize];
        if declaration.is_open
            || declaration.is_abstract
            || declaration.is_sealed
            || declaration.is_interface
        {
            return false;
        }
        !declaration.is_enum
            || !self
                .classes
                .iter()
                .any(|entry| entry.is_enum_entry && entry.superclass == declaration.fq_name)
    }

    /// Whether a call naming `function` as a member of `class` can only run `function` itself:
    /// the class admits no subclass to override the member, and the member has a body of its own.
    pub fn is_final_class_member(&self, class: super::ClassId, function: super::FunId) -> bool {
        self.class_admits_no_subclass(class)
            && self.classes[class as usize].methods.contains(&function)
            && self.functions[function as usize].body.is_some()
    }

    /// The class declaring the member `function` and its place among the class's methods.
    pub(crate) fn method_slot(&self, function: super::FunId) -> Option<(super::ClassId, u32)> {
        let owner = self.functions[function as usize].dispatch_receiver?;
        let class = self.class_id_by_name(owner)?;
        let index = self.classes[class as usize]
            .methods
            .iter()
            .position(|&method| method == function)?;
        Some((class, u32::try_from(index).ok()?))
    }

    pub(crate) fn record_declared_class_self_type(&mut self, classifier: TypeName, self_type: Ty) {
        assert_eq!(self_type.kotlin_class_internal(), Some(classifier));
        let previous = self.declared_class_self_types.insert(classifier, self_type);
        assert!(
            previous.is_none_or(|previous| previous == self_type),
            "a class declaration cannot change its checked self application"
        );
    }

    /// Add a class the backend generates, such as a suspend lambda's. It declares no type
    /// parameters of its own, so its self type is the bare class.
    pub fn add_generated_class(&mut self, class: IrClass) -> super::ClassId {
        assert!(
            class.type_params.is_empty(),
            "a generated class declares no type parameters"
        );
        self.record_declared_class_self_type(class.fq_name, Ty::obj_name(class.fq_name));
        self.add_class(class)
    }

    /// Carry each recorded self application through a classifier rename: a local classifier
    /// realized under its physical name keeps the self type its declaration checked.
    pub(super) fn rename_declared_class_self_types(
        &mut self,
        rename: impl Fn(TypeName) -> TypeName,
        retype: impl Fn(Ty) -> Ty,
    ) {
        self.declared_class_self_types = std::mem::take(&mut self.declared_class_self_types)
            .into_iter()
            .map(|(classifier, self_type)| (rename(classifier), retype(self_type)))
            .collect();
    }

    /// A lowering checkpoint retains immutable declaration facts, including owners whose class
    /// storage has not been materialized in this file yet.
    pub(crate) fn declared_class_self_type_owners(&self) -> crate::fx_hash::HashSet<TypeName> {
        self.declared_class_self_types.keys().copied().collect()
    }

    pub(crate) fn restore_declared_class_self_type_owners(
        &mut self,
        owners: &crate::fx_hash::HashSet<TypeName>,
    ) {
        self.declared_class_self_types
            .retain(|owner, _| owners.contains(owner));
    }

    pub fn declared_class_self_type(&self, classifier: TypeName) -> Option<Ty> {
        self.declared_class_self_types.get(&classifier).copied()
    }

    pub fn mark_synthetic_class(&mut self, internal: TypeName) {
        self.synthetic_classes.insert(internal);
    }

    pub fn is_synthetic_class(&self, internal: TypeName) -> bool {
        self.synthetic_classes.contains(&internal)
    }

    pub(crate) fn mark_declarationless_class(
        &mut self,
        internal: TypeName,
        visibility: IrDeclarationlessVisibility,
    ) {
        self.declarationless_classes.insert(internal, visibility);
    }

    /// The visibility a class generated without a declaration was given, if it is one.
    pub fn declarationless_class(&self, internal: TypeName) -> Option<IrDeclarationlessVisibility> {
        self.declarationless_classes.get(&internal).copied()
    }

    pub fn mark_deprecated_class(&mut self, internal: TypeName) {
        self.deprecated_classes.insert(internal);
    }

    pub fn is_deprecated_class(&self, internal: TypeName) -> bool {
        self.deprecated_classes.contains(&internal)
    }

    pub fn insert_class_ctor_defaults(&mut self, internal: &str, defaults: Vec<Option<u32>>) {
        self.insert_class_ctor_defaults_name(crate::types::type_name(internal), defaults);
    }

    pub fn insert_class_ctor_defaults_name(
        &mut self,
        internal: TypeName,
        defaults: Vec<Option<u32>>,
    ) {
        self.class_ctor_defaults.insert(internal, defaults);
    }

    pub fn class_ctor_defaults(&self, internal: &str) -> Option<&Vec<Option<u32>>> {
        self.class_ctor_defaults_name(crate::types::type_name(internal))
    }

    pub fn class_ctor_defaults_name(&self, internal: TypeName) -> Option<&Vec<Option<u32>>> {
        self.class_ctor_defaults.get(&internal)
    }

    /// Checked primary-constructor default expressions, each an independently emitted value root.
    pub fn class_ctor_default_roots(&self) -> impl Iterator<Item = ExprId> + '_ {
        self.class_ctor_defaults
            .values()
            .flat_map(|defaults| defaults.iter().flatten().copied())
    }

    pub fn take_class_ctor_defaults_name(
        &mut self,
        internal: TypeName,
    ) -> Option<Vec<Option<u32>>> {
        self.class_ctor_defaults.remove(&internal)
    }

    pub fn insert_class_signature(&mut self, internal: &str, sig: IrGenericSig) {
        self.insert_class_signature_name(crate::types::type_name(internal), sig);
    }

    pub fn insert_class_signature_name(&mut self, internal: TypeName, sig: IrGenericSig) {
        self.class_signatures.insert(internal, sig);
    }

    /// The class type parameter declared under the identity `semantic_name`, whichever class
    /// declares it: an inner class names its enclosing classes' parameters by these identities.
    pub fn class_type_parameter_by_identity(
        &self,
        semantic_name: &str,
    ) -> Option<&IrTypeParameter> {
        self.class_signatures
            .values()
            .flat_map(|signature| signature.type_params.iter())
            .find(|parameter| parameter.semantic_name == semantic_name)
    }

    pub fn class_signature(&self, internal: &str) -> Option<&IrGenericSig> {
        self.class_signatures
            .get(&crate::types::type_name(internal))
    }

    pub fn class_signature_name(&self, internal: crate::types::TypeName) -> Option<&IrGenericSig> {
        self.class_signatures.get(&internal)
    }

    /// What a value read as the type parameter `ty` is checked against: the erasure recorded on
    /// the parameter's own declaration, found in the signature of `function` or of `class`.
    /// `None` when `ty` is not a declared parameter of either, or erases to `Any?`.
    pub fn declared_parameter_erasure(
        &self,
        ty: Ty,
        function: Option<u32>,
        class: Option<TypeName>,
    ) -> Option<Ty> {
        let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = ty.non_null().kind() else {
            return None;
        };
        let class = class.or_else(|| {
            function.and_then(|function| self.functions[function as usize].dispatch_receiver)
        });
        let signatures = function
            .and_then(|function| self.signatures.get(&function))
            .into_iter()
            .chain(class.and_then(|class| self.class_signature_name(class)));
        let recorded = signatures
            .flat_map(|signature| signature.declared_type_parameters())
            .find(|parameter| parameter.semantic_name == name.as_str())?
            .erased_upper_bound?;
        (recorded.non_null() != Ty::obj("kotlin/Any")).then_some(recorded)
    }

    /// Record the signature a lowering gives a class it generated, when it differs from the
    /// declared one: kotlinx.serialization's bounded `$serializer` type parameters, and a suspend
    /// function's continuation class, which has no declaration.
    pub fn insert_lowered_class_signature(&mut self, internal: TypeName, sig: IrGenericSig) {
        self.lowered_class_signatures.insert(internal, sig);
    }

    /// The signature the class's classfile is written from: its lowered one, else its declaration.
    pub fn lowered_class_signature(&self, internal: TypeName) -> Option<&IrGenericSig> {
        self.lowered_class_signatures
            .get(&internal)
            .or_else(|| self.class_signatures.get(&internal))
    }

    /// `class` applied to its own type parameters (`C<T>`): the type of its `this`.
    pub fn class_type(&self, class: &IrClass) -> Ty {
        let arguments: Vec<Ty> = self
            .class_signature_name(class.fq_name)
            .map(|signature| {
                signature
                    .type_params
                    .iter()
                    .map(IrTypeParameter::ty)
                    .collect()
            })
            .unwrap_or_default();
        Ty::obj_args_name(class.fq_name, &arguments)
    }

    pub fn insert_field_signatures(&mut self, internal: &str, sigs: Vec<(String, String)>) {
        self.field_signatures
            .insert(crate::types::type_name(internal), sigs);
    }

    /// Whether this exact owner retains field-signature records whose declaration roles are opaque.
    pub(crate) fn has_field_signatures(&self, owner: crate::types::TypeName) -> bool {
        self.field_signatures
            .get(&owner)
            .is_some_and(|records| !records.is_empty())
    }

    pub fn field_signatures(&self, internal: &str) -> Option<&Vec<(String, String)>> {
        self.field_signatures
            .get(&crate::types::type_name(internal))
    }
}

#[cfg(test)]
mod tests {
    use crate::ir::{IrClass, IrExpr, IrFile, IrFunction};
    use crate::types::{type_name, Ty};

    #[test]
    fn detach_class_method_reindexes_subsequent_method_calls() {
        let mut ir = IrFile::default();
        let owner_name = type_name("Owner");
        let other_name = type_name("Other");
        let make_fn = |name: &str, dispatch_receiver| IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: false,
            dispatch_receiver: Some(dispatch_receiver),
            param_checks: Vec::new(),
        };
        let f0 = ir.add_fun(make_fn("first", owner_name));
        let f1 = ir.add_fun(make_fn("second", owner_name));
        let f2 = ir.add_fun(make_fn("third", owner_name));
        let other_fn = ir.add_fun(make_fn("other", other_name));

        let mut owner = IrClass::synthetic(owner_name);
        owner.methods = vec![f0, f1, f2];
        let owner_id = ir.add_class(owner);

        let mut other = IrClass::synthetic(other_name);
        other.methods = vec![f0, other_fn];
        let other_id = ir.add_class(other);

        ir.note_class_method(owner_id, f0);
        ir.note_class_method(other_id, f0);

        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let call_second = ir.add_expr(IrExpr::MethodCall {
            class: owner_id,
            index: 1,
            receiver,
            args: Vec::new(),
            type_arguments: Box::default(),
        });
        let call_third = ir.add_expr(IrExpr::MethodCall {
            class: owner_id,
            index: 2,
            receiver,
            args: Vec::new(),
            type_arguments: Box::default(),
        });
        let call_other = ir.add_expr(IrExpr::MethodCall {
            class: other_id,
            index: 1,
            receiver,
            args: Vec::new(),
            type_arguments: Box::default(),
        });

        ir.detach_class_method(f0);

        assert_eq!(ir.classes[owner_id as usize].methods, vec![f1, f2]);
        assert_eq!(ir.classes[other_id as usize].methods, vec![other_fn]);
        assert!(!ir.class_method_owners.contains_key(&f0));
        assert!(matches!(
            ir.expr(call_second),
            IrExpr::MethodCall { class, index: 0, .. } if *class == owner_id
        ));
        assert!(matches!(
            ir.expr(call_third),
            IrExpr::MethodCall { class, index: 1, .. } if *class == owner_id
        ));
        assert!(matches!(
            ir.expr(call_other),
            IrExpr::MethodCall { class, index: 0, .. } if *class == other_id
        ));
    }

    #[test]
    fn rearrange_class_methods_keeps_method_calls_on_their_functions() {
        let mut ir = IrFile::default();
        let owner_name = type_name("Owner");
        let add = |ir: &mut IrFile, name: &str| {
            ir.add_fun(IrFunction {
                name: name.to_string(),
                params: Vec::new(),
                ret: Ty::Unit,
                body: None,
                is_static: false,
                dispatch_receiver: Some(owner_name),
                param_checks: Vec::new(),
            })
        };
        let first = add(&mut ir, "first");
        let second = add(&mut ir, "second");
        let inserted = add(&mut ir, "inserted");

        let mut owner = IrClass::synthetic(owner_name);
        owner.methods = vec![first, second];
        let owner_id = ir.add_class(owner);

        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let calls = [0, 1].map(|index| {
            ir.add_expr(IrExpr::MethodCall {
                class: owner_id,
                index,
                receiver,
                args: Vec::new(),
                type_arguments: Box::default(),
            })
        });

        ir.rearrange_class_methods(owner_id, |methods| methods.insert(1, inserted));
        ir.rearrange_class_methods(owner_id, |methods| methods.rotate_left(1));

        assert_eq!(
            ir.classes[owner_id as usize].methods,
            vec![inserted, second, first]
        );
        assert!(matches!(
            ir.expr(calls[0]),
            IrExpr::MethodCall { index: 2, .. }
        ));
        assert!(matches!(
            ir.expr(calls[1]),
            IrExpr::MethodCall { index: 1, .. }
        ));
    }
}
