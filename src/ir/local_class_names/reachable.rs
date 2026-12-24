//! Classifier remapping for one reachable inline expansion.
//!
//! This owns detaching lambda implementations shared with an inline template and remapping the
//! copied expression/function/class facts. Whole-file and physical local-class naming stay in the
//! parent module.

use super::super::IrFile;
use super::*;

impl IrFile {
    /// Rename classifiers reachable from one inline expansion.
    ///
    /// [`Self::remap_classifier_identities`] rewrites the whole file, including the declaration a
    /// copy was taken from. This walk uses that same type, expression, and class-field contract on
    /// `roots`, on functions whose bodies copied lambda edges own, and on classes named by a value
    /// of `names`. `owned_expressions` is the exact cloned-expression boundary. A child outside
    /// that set is a substituted caller operand, not part of the inline template copy.
    ///
    /// Cloning an expression shares a lambda's `impl_fn` with the inline template. Remapping that
    /// function in place would retarget every call site. An implementation referenced from outside
    /// this walk is cloned once. `detached_impls` records those clones so a later walk of the same
    /// expansion updates them in place instead of cloning again.
    pub(crate) fn remap_reachable_classifier_identities(
        &mut self,
        names: &HashMap<TypeName, TypeName>,
        roots: impl IntoIterator<Item = ExprId>,
        owned_expressions: &HashSet<ExprId>,
        detached_impls: &mut HashSet<FunId>,
    ) -> Vec<DetachedLambdaImplementation> {
        let names = &IdentityRemap::classifiers(names);
        if names.is_identity() {
            return Vec::new();
        }
        let class_ids = self
            .classes
            .iter()
            .enumerate()
            .filter_map(|(index, class)| {
                let target = remapped_name(class.fq_name, names);
                (target != class.fq_name).then_some(())?;
                let target = self.class_id_by_name(target)?;
                Some((index as ClassId, target))
            })
            .collect::<HashMap<_, _>>();
        let implementation_sites = self
            .exprs
            .iter()
            .enumerate()
            .filter_map(|(index, expr)| match expr {
                IrExpr::Lambda { impl_fn, .. } => Some((index as ExprId, *impl_fn)),
                IrExpr::Call {
                    callee: call_callee,
                    ..
                } if let Callee::Local { function, .. } = &**call_callee
                    && self.lambda_origins.contains_key(function) =>
                {
                    Some((index as ExprId, *function))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut closure = HashSet::default();
        let mut pending = roots.into_iter().collect::<Vec<_>>();
        while let Some(expression) = pending.pop() {
            if !owned_expressions.contains(&expression) || !closure.insert(expression) {
                continue;
            }
            super::super::for_each_child(&self.exprs, expression, &mut |child| {
                if owned_expressions.contains(&child) {
                    pending.push(child);
                }
            });
        }

        let mut seen = HashSet::default();
        let mut pending = closure.iter().copied().collect::<Vec<_>>();
        let mut local_clones = HashMap::default();
        let mut new_detached = Vec::new();
        let mut reachable_implementations = HashSet::default();
        while let Some(expression) = pending.pop() {
            if !seen.insert(expression) {
                continue;
            }
            if let IrExpr::Lambda {
                impl_fn: source,
                inline_body,
                ..
            } = self.exprs[expression as usize]
            {
                let impl_fn = if let Some(existing) = detached_impl(
                    source,
                    expression,
                    &implementation_sites,
                    &closure,
                    &local_clones,
                    detached_impls,
                    self.class_method_owners.get(&source).is_some_and(|owners| {
                        owners.iter().any(|owner| class_ids.contains_key(owner))
                    }),
                ) {
                    existing
                } else {
                    let parent = self
                        .callable_reference_enclosures
                        .get(&expression)
                        .and_then(|enclosure| match enclosure {
                            super::super::IrEnclosure::Lambda(owner) => {
                                local_clones.get(owner).copied()
                            }
                            _ => None,
                        });
                    let cloned = detach_lambda_impl(self, source);
                    local_clones.insert(source, cloned);
                    detached_impls.insert(cloned);
                    new_detached.push(DetachedLambdaImplementation {
                        source,
                        target: cloned,
                        parent,
                        order: expression,
                        class_site: true,
                    });
                    cloned
                };
                if let IrExpr::Lambda { impl_fn: slot, .. } = &mut self.exprs[expression as usize] {
                    *slot = impl_fn;
                }
                // An anonymous function cannot splice its body directly because its local return
                // must stay local. Its inline body is therefore a direct call to the same
                // implementation recorded on the Lambda node. When a shared implementation is
                // detached for this copy, keep those two stable identity edges together; leaving
                // the call on the source function gives it the declaration-class descriptor.
                if impl_fn != source {
                    if let Some(inline_body) = inline_body {
                        retarget_direct_inline_implementation(
                            &mut self.exprs[inline_body as usize],
                            source,
                            impl_fn,
                        );
                    }
                }
                reachable_implementations.insert(impl_fn);
                if let Some(body) = self.functions[impl_fn as usize].body {
                    extend_owned_implementation(&self.exprs, body, &mut closure, &mut pending);
                }
            } else if let Some(source) = match self.exprs[expression as usize] {
                IrExpr::Call {
                    callee: ref call_callee,
                    ..
                } if let Callee::Local { function, .. } = &**call_callee
                    && self.lambda_origins.contains_key(function) =>
                {
                    Some(*function)
                }
                _ => None,
            } {
                // Common inlining can consume the `Lambda` node while retaining a direct call to
                // its implementation. Always detach this copied edge: the specialization record
                // is the exact fact that lets a backend place it with the copied class without
                // reinterpreting every ordinary direct source-lambda call as a relocation request.
                let impl_fn = if let Some(existing) = detached_impl(
                    source,
                    expression,
                    &implementation_sites,
                    &closure,
                    &local_clones,
                    detached_impls,
                    true,
                ) {
                    existing
                } else {
                    let cloned = detach_lambda_impl(self, source);
                    local_clones.insert(source, cloned);
                    detached_impls.insert(cloned);
                    new_detached.push(DetachedLambdaImplementation {
                        source,
                        target: cloned,
                        parent: None,
                        order: expression,
                        class_site: false,
                    });
                    cloned
                };
                if impl_fn != source {
                    retarget_direct_inline_implementation(
                        &mut self.exprs[expression as usize],
                        source,
                        impl_fn,
                    );
                }
                reachable_implementations.insert(impl_fn);
                if let Some(body) = self.functions[impl_fn as usize].body {
                    extend_owned_implementation(&self.exprs, body, &mut closure, &mut pending);
                }
            }
            remap_expression(&mut self.exprs[expression as usize], names);
            remap_expression_class_ids(&mut self.exprs[expression as usize], &class_ids);
            let mut children = Vec::new();
            super::super::for_each_child(&self.exprs, expression, &mut |child| {
                if closure.contains(&child) {
                    children.push(child);
                }
            });
            pending.extend(children);
        }

        let mut owned = self
            .functions
            .iter()
            .enumerate()
            .filter_map(|(index, function)| {
                function
                    .body
                    .is_some_and(|body| seen.contains(&body))
                    .then_some(index as FunId)
            })
            .collect::<Vec<_>>();
        // Common inline lowering can consume an implementation body before an enclosing
        // anonymous class is copied. Its signature still belongs to this reachable copy: a
        // bodyless static helper may take the anonymous object as a capture parameter, and leaving
        // that parameter on the declaration class makes the copied call site unverifiable.
        owned.extend(reachable_implementations);
        owned.sort_unstable();
        owned.dedup();
        for function in owned {
            remap_owned_function(self, function, names);
        }

        let placeholders = names.classifiers.values().copied().collect::<HashSet<_>>();
        let copies = self
            .classes
            .iter()
            .enumerate()
            .filter_map(|(index, class)| {
                placeholders
                    .contains(&class.fq_name)
                    .then_some(index as ClassId)
            })
            .collect::<Vec<_>>();
        for class in copies {
            remap_copied_class(self, class, names);
        }
        for expression_id in seen {
            remap_expression_facts(self, expression_id, names);
        }
        new_detached
    }
}

impl IrFile {
    /// Rename the classifiers `names` regenerated inside the bodies of the call-site copy `class`
    /// in that copy's own declaration: its fields, properties, override edges, and capture facts. The copy's
    /// bodies are renamed by [`Self::remap_reachable_classifier_identities`]; its declaration was
    /// taken before those nested classes were regenerated, so it still names their declarations.
    pub(crate) fn remap_copied_class_identities(
        &mut self,
        class: ClassId,
        names: &HashMap<TypeName, TypeName>,
    ) {
        let names = &IdentityRemap::classifiers(names);
        if !names.is_identity() {
            remap_copied_class(self, class, names);
        }
    }
}

fn remap_copied_class(ir: &mut IrFile, class: ClassId, names: &IdentityRemap<'_>) {
    remap_class(&mut ir.classes[class as usize], names);
    let class_name = ir.classes[class as usize].fq_name;
    if let Some(overrides) = ir.property_overrides.get_mut(&class_name) {
        overrides
            .iter_mut()
            .for_each(|edge| property_override(edge, names));
    }
    if let Some(overrides) = ir.function_overrides.get_mut(&class_name) {
        overrides
            .iter_mut()
            .for_each(|edge| function_override(edge, names));
    }
    if let Some(provenance) = ir.local_class_name_provenance.get_mut(&class) {
        local_class_name_provenance(provenance, names);
    }
    if let Some(specialized) = ir.specialized_anonymous_classes.get_mut(&class) {
        specialized
            .bindings
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        specialized
            .reified_bindings
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
    }
    remap_class_value(&mut ir.shared_class_capture_fields, class, names);
    remap_class_value(&mut ir.shared_super_capture_parameters, class, names);
    remap_secondary_capture(ir, class, names);
}

/// Once a copied lambda edge selects an implementation, that implementation body belongs to the
/// copy even though it is not a direct child of the `Lambda` expression. In contrast, ordinary
/// child expressions outside `owned_expressions` are substituted caller operands and must retain
/// their caller ownership.
fn extend_owned_implementation(
    expressions: &[IrExpr],
    root: ExprId,
    closure: &mut HashSet<ExprId>,
    pending: &mut Vec<ExprId>,
) {
    let mut bodies = vec![root];
    while let Some(expression) = bodies.pop() {
        if !closure.insert(expression) {
            continue;
        }
        pending.push(expression);
        super::super::for_each_child(expressions, expression, &mut |child| bodies.push(child));
    }
}

fn retarget_direct_inline_implementation(expression: &mut IrExpr, source: FunId, target: FunId) {
    if let IrExpr::Call {
        callee: call_callee,
        ..
    } = expression
    {
        if let Callee::Local { function, .. } = &mut **call_callee {
            if *function == source {
                *function = target;
            }
        }
    }
}

fn detached_impl(
    impl_fn: FunId,
    expression: ExprId,
    implementation_sites: &[(ExprId, FunId)],
    closure: &HashSet<ExprId>,
    local_clones: &HashMap<FunId, FunId>,
    detached_impls: &HashSet<FunId>,
    owned_by_remapped_class: bool,
) -> Option<FunId> {
    if detached_impls.contains(&impl_fn) {
        return Some(impl_fn);
    }
    if let Some(cloned) = local_clones.get(&impl_fn).copied() {
        return Some(cloned);
    }
    let shared = implementation_sites.iter().any(|(site, function)| {
        *function == impl_fn && *site != expression && !closure.contains(site)
    });
    // A private implementation physically owned by the declaration class cannot serve the
    // copied class even when this is its only remaining expression site. Detach it just as we do
    // for a shared site; the target backend can then place the copy with its emitting class.
    if shared || owned_by_remapped_class {
        None
    } else {
        Some(impl_fn)
    }
}

fn detach_lambda_impl(ir: &mut IrFile, source: FunId) -> FunId {
    let mut shape = ir.functions[source as usize].clone();
    shape.body = shape
        .body
        .map(|body| super::super::clone_expression_dag(ir, body).0);
    let consumed = shape.body.is_none();
    let target = super::super::clone::clone_class_method(ir, source, shape, &HashMap::default());
    // `inline_only` and `must_inline` describe how the source lambda's existing sites were
    // consumed. This detached implementation belongs to a newly copied site and must remain
    // available until that site's own representation pass either consumes or realizes it. Keeping
    // the source state can emit a continuation for the copy while dropping the method it re-enters.
    // A source whose body a splice already consumed has no body to copy: the copy is that same
    // consumed implementation, with no method of its own to realize.
    if !consumed {
        ir.inline_only_fns.remove(&target);
        ir.must_inline_lambdas.remove(&target);
    }
    target
}

fn remap_owned_function(ir: &mut IrFile, function: FunId, names: &IdentityRemap<'_>) {
    {
        let shape = &mut ir.functions[function as usize];
        tys(&mut shape.params, names);
        shape.ret = ty(shape.ret, names);
        if let Some(owner) = &mut shape.dispatch_receiver {
            name(owner, names);
        }
    }
    if let Some(applied) = ir.function_annotations.get_mut(&function) {
        annotations(applied, names);
    }
    for parameter in &mut ir.declared_parameters_mut(function).annotations {
        annotations(parameter, names);
    }
    ir.remap_lambda_type_parameter_classifiers(function, |value| ty(value, names));
    if let Some(signature) = ir.signatures.get_mut(&function) {
        generic_signature(signature, names);
    }
    if let Some(spellings) = ir.facts_mut(function).declared_spellings.as_mut() {
        declared_spellings(spellings, names);
    }
    if let Some(parameters) = ir.callable_bound_type_parameters.get_mut(&function) {
        type_parameters(parameters, names);
    }
    if let Some((parameters, result)) = ir.member_semantic_sigs.get_mut(&function) {
        tys(parameters, names);
        *result = ty(*result, names);
    }
    if let Some((parameters, result)) = ir.suspend_declared_sigs.get_mut(&function) {
        tys(parameters, names);
        *result = ty(*result, names);
    }
    if let Some((_, parameters, result)) = ir.vc_declared_sigs.get_mut(&function) {
        tys(parameters, names);
        *result = ty(*result, names);
    }
    if let Some(parameters) = ir.default_stub_boxed_params.get_mut(&function) {
        for (_, parameter) in parameters {
            *parameter = ty(*parameter, names);
        }
    }
    if let Some(result) = ir.value_class_suspend_returns.get_mut(&function) {
        value_class_suspend_result(result, names);
    }
    if let Some((classifier, _)) = ir.jvm_suspend_impl_bodies.get_mut(&function) {
        name(classifier, names);
    }
    if let Some((parameters, result)) = ir.lambda_sam_signature.get_mut(&function) {
        tys(parameters, names);
        *result = ty(*result, names);
    }
    if let Some((parameters, result)) = ir.lambda_sam_jvm_signature.get_mut(&function) {
        tys(parameters, names);
        *result = ty(*result, names);
    }
    if let Some(origin) = ir.lambda_origins.get_mut(&function) {
        origin
            .lexical_owner
            .iter_mut()
            .for_each(|value| name(value, names));
        if let Some(provenance) = &mut origin.class_provenance {
            local_class_name_provenance(provenance, names);
        }
    }
    if let Some(classifier) = ir.lambda_class_names.get_mut(&function) {
        name(classifier, names);
    }
    let captures = ir
        .shared_capture_parameters
        .iter()
        .filter(|((owner, _), _)| *owner == function)
        .map(|((_, ordinal), value)| (*ordinal, *value))
        .collect::<Vec<_>>();
    for (ordinal, value) in captures {
        ir.shared_capture_parameters
            .insert((function, ordinal), ty(value, names));
    }
}

fn remap_class_value<K>(
    map: &mut HashMap<(ClassId, K), Ty>,
    class: ClassId,
    names: &IdentityRemap<'_>,
) where
    K: Eq + std::hash::Hash + Copy,
{
    let keys = map
        .keys()
        .copied()
        .filter(|(owner, _)| *owner == class)
        .collect::<Vec<_>>();
    for key in keys {
        if let Some(value) = map.get_mut(&key) {
            *value = ty(*value, names);
        }
    }
}

fn remap_secondary_capture(ir: &mut IrFile, class: ClassId, names: &IdentityRemap<'_>) {
    let keys = ir
        .shared_secondary_super_capture_parameters
        .keys()
        .copied()
        .filter(|(owner, _, _)| *owner == class)
        .collect::<Vec<_>>();
    for key in keys {
        if let Some(value) = ir.shared_secondary_super_capture_parameters.get_mut(&key) {
            *value = ty(*value, names);
        }
    }
}
