//! Stable declaration references collected from checked body expressions and statements.

use super::*;
use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind};

fn resolved_call_declaration(call: &ResolvedCall) -> Option<DeclarationId> {
    match call {
        ResolvedCall::Member(resolved) => resolved.member.stable_declaration,
        ResolvedCall::TopLevel(call) => call.stable_declaration,
        ResolvedCall::Companion(member) => member.stable_declaration,
        ResolvedCall::Extension(extension) => extension.stable_declaration,
        ResolvedCall::MemberExtension {
            stable_declaration, ..
        } => *stable_declaration,
        ResolvedCall::LocalFunction(_) => None,
    }
}

fn record_property_access_declarations(
    access: &ResolvedPropertyAccess,
    record: &mut impl FnMut(DeclarationId),
) {
    for candidate in [
        access.property.stable_declaration,
        access.property.getter_declaration,
        access.property.setter_declaration,
    ]
    .into_iter()
    .flatten()
    {
        record(candidate);
    }
}

fn record_callable_ref_target_declarations(
    target: &CallableReferenceTarget,
    record: &mut impl FnMut(DeclarationId),
) {
    match target {
        CallableReferenceTarget::Classifier(member)
        | CallableReferenceTarget::Member { member, .. } => {
            if let Some(declaration) = member.stable_declaration {
                record(declaration);
            }
        }
        CallableReferenceTarget::Extension {
            stable_declaration, ..
        } => {
            if let Some(declaration) = stable_declaration {
                record(*declaration);
            }
        }
        CallableReferenceTarget::Property(property) => {
            if let Some(declaration) = property.stable_declaration {
                record(declaration);
            }
        }
        CallableReferenceTarget::TopLevelProperty(property) => {
            for candidate in [
                property.stable_declaration,
                property.getter_declaration,
                property.setter_declaration,
            ]
            .into_iter()
            .flatten()
            {
                record(candidate);
            }
        }
        CallableReferenceTarget::ClassifierProperty { .. } => {}
    }
}

fn record_expr_lowering_declarations(
    lowering: &ExprLowering,
    record: &mut impl FnMut(DeclarationId),
) {
    match lowering {
        ExprLowering::LateinitInitialized { declaration } => {
            if let Some(declaration) = declaration {
                record(*declaration);
            }
        }
        ExprLowering::TopLevelFunctionRef(reference) => {
            if let Some(declaration) = reference.stable_declaration {
                record(declaration);
            }
        }
        ExprLowering::AdaptedRef {
            stable_declaration, ..
        } => {
            if let Some(declaration) = stable_declaration {
                record(*declaration);
            }
        }
        ExprLowering::CallableReference { target, .. }
        | ExprLowering::AdaptedCallableReference { target, .. } => {
            record_callable_ref_target_declarations(target, record);
        }
        ExprLowering::AssociatedPropertyRead {
            stable_declaration, ..
        }
        | ExprLowering::MemberPropertyRead {
            stable_declaration, ..
        }
        | ExprLowering::MemberExtensionPropertyRead {
            stable_declaration, ..
        } => {
            if let Some(declaration) = stable_declaration {
                record(*declaration);
            }
        }
        ExprLowering::ExtensionPropertyGet { access }
        | ExprLowering::TopLevelPropertyGet(access)
        | ExprLowering::TopLevelPropertyIncDec(access) => {
            record_property_access_declarations(access, record);
        }
        ExprLowering::ImplicitPropertyIncDec(target) => match &**target {
            ImplicitPropertyWriteTarget::Member {
                stable_declaration,
                getter,
                ..
            } => {
                if let Some(declaration) = stable_declaration.or_else(|| {
                    getter
                        .as_ref()
                        .and_then(|member| member.member.stable_declaration)
                }) {
                    record(declaration);
                }
            }
            ImplicitPropertyWriteTarget::Extension { access, .. } => {
                record_property_access_declarations(access, record);
            }
        },
        ExprLowering::Invoke {
            kind: InvokeKind::Operator { target, .. },
            ..
        } => {
            if let Some(declaration) = resolved_call_declaration(target) {
                record(declaration);
            }
        }
        ExprLowering::SafePropertyInvoke { property, kind, .. } => {
            record_expr_lowering_declarations(property, record);
            if let InvokeKind::Operator { target, .. } = kind {
                if let Some(declaration) = resolved_call_declaration(target) {
                    record(declaration);
                }
            }
        }
        ExprLowering::ConstructorCaptures(_)
        | ExprLowering::BuiltinUnaryCall { .. }
        | ExprLowering::RuntimeTypeTest { .. }
        | ExprLowering::RuntimeCast { .. }
        | ExprLowering::ExtensionFunctionBinding { .. }
        | ExprLowering::PluginExpression(_)
        | ExprLowering::ClassStorageRead(_)
        | ExprLowering::EnumEntryStorageRead { .. }
        | ExprLowering::EnumEntryPropertyRead { .. }
        | ExprLowering::BackingFieldRead { .. }
        | ExprLowering::LocalFunction { .. }
        | ExprLowering::AdaptedLocalFunctionRef { .. }
        | ExprLowering::SamConstructorReference { .. }
        | ExprLowering::ConstructorRef { .. }
        | ExprLowering::FunctionInvokeReference { .. }
        | ExprLowering::UnavailableCallableReference { .. }
        | ExprLowering::Unavailable { .. }
        | ExprLowering::Erased
        | ExprLowering::IncDecAccessOperands(_)
        | ExprLowering::CompilerSynthetic(_)
        | ExprLowering::SamConstructor { .. }
        | ExprLowering::Lambda(_)
        | ExprLowering::SingletonValue(_)
        | ExprLowering::ClassifierPropertyRead { .. }
        | ExprLowering::LabeledThisInner
        | ExprLowering::LabeledThisDispatch
        | ExprLowering::IntrinsicProperty(_)
        | ExprLowering::ClassLiteral { .. }
        | ExprLowering::Invoke {
            kind: InvokeKind::Function { .. },
            ..
        }
        | ExprLowering::ReceiverFnInvoke { .. } => {}
    }
}

fn record_stmt_lowering_declarations(
    lowering: &StmtLowering,
    record: &mut impl FnMut(DeclarationId),
) {
    match lowering {
        StmtLowering::PlusAssign(target) => {
            if let Some(declaration) = resolved_call_declaration(&target.call) {
                record(declaration);
            }
        }
        StmtLowering::ImplicitPropertyWrite(target) => match &**target {
            ImplicitPropertyWriteTarget::Member {
                stable_declaration,
                getter,
                ..
            } => {
                if let Some(declaration) = stable_declaration.or_else(|| {
                    getter
                        .as_ref()
                        .and_then(|member| member.member.stable_declaration)
                }) {
                    record(declaration);
                }
            }
            ImplicitPropertyWriteTarget::Extension { access, .. } => {
                record_property_access_declarations(access, record);
            }
        },
        StmtLowering::MemberPropertyWrite {
            stable_declaration,
            setter_declaration,
            ..
        } => {
            for candidate in [*stable_declaration, *setter_declaration]
                .into_iter()
                .flatten()
            {
                record(candidate);
            }
        }
        StmtLowering::AssociatedPropertyWrite {
            stable_declaration, ..
        }
        | StmtLowering::MemberExtensionPropertyWrite {
            stable_declaration, ..
        } => {
            if let Some(declaration) = stable_declaration {
                record(*declaration);
            }
        }
        StmtLowering::SuperPropertyWrite { target } => {
            for candidate in [target.stable_declaration, target.property_declaration]
                .into_iter()
                .flatten()
            {
                record(candidate);
            }
        }
        StmtLowering::ExtensionPropertyWrite { access }
        | StmtLowering::TopLevelPropertySet(access) => {
            record_property_access_declarations(access, record);
        }
        StmtLowering::LocalFunction(_)
        | StmtLowering::OverloadedAssignment { .. }
        | StmtLowering::BackingFieldWrite { .. }
        | StmtLowering::DeferredPropertyWrite { .. }
        | StmtLowering::Erased => {}
    }
}

/// Select the minimal enclosing-classifier surface needed by retained inline callables without
/// publishing unrelated deferred sibling methods on those classifiers.
pub(super) fn collect_inline_enclosing_exact_declarations(
    file: &File,
    index: &crate::fir::ResolvedModuleIndex,
    info: &TypeInfo,
    inline_owners: &[DeclarationId],
    enclosing_classifiers: &[DeclarationId],
) -> Vec<DeclarationId> {
    if enclosing_classifiers.is_empty() {
        return Vec::new();
    }
    let mut exact = HashSet::<DeclarationId>::default();
    let mut classifiers = Vec::<DeclarationId>::new();
    let mut seen_classifiers = HashSet::<DeclarationId>::default();
    for &classifier in enclosing_classifiers {
        let mut current = Some(classifier);
        while let Some(candidate) = current {
            let Some(header) = index.declaration_header(candidate) else {
                break;
            };
            if header.kind != DeclarationKind::Classifier
                || !header.flags.has(DeclarationFlags::LOCAL_CLASS)
            {
                break;
            }
            if seen_classifiers.insert(candidate) {
                exact.insert(candidate);
                classifiers.push(candidate);
            }
            current = header
                .owner
                .or_else(|| {
                    index
                        .declaration_anchor(candidate)
                        .and_then(|anchor| anchor.owner)
                })
                .or_else(|| index.local_classifier_lexical_root(candidate));
        }
    }
    for &classifier in &classifiers {
        for &member in index.owned_declarations(classifier) {
            let Some(kind) = index
                .declaration_anchor(member)
                .map(|anchor| anchor.kind)
                .or_else(|| index.declaration_header(member).map(|header| header.kind))
            else {
                continue;
            };
            if matches!(
                kind,
                DeclarationKind::Constructor
                    | DeclarationKind::Property
                    | DeclarationKind::Accessor
            ) {
                exact.insert(member);
                if kind == DeclarationKind::Property {
                    for &child in index.owned_declarations(member) {
                        let child_kind = index
                            .declaration_anchor(child)
                            .map(|anchor| anchor.kind)
                            .or_else(|| index.declaration_header(child).map(|header| header.kind));
                        if child_kind == Some(DeclarationKind::Accessor) {
                            exact.insert(child);
                        }
                    }
                }
            }
        }
    }

    let is_enclosing_sibling_function = |declaration: DeclarationId| -> bool {
        let kind = index
            .declaration_anchor(declaration)
            .map(|anchor| anchor.kind)
            .or_else(|| {
                index
                    .declaration_header(declaration)
                    .map(|header| header.kind)
            });
        if kind != Some(DeclarationKind::Function) {
            return false;
        }
        let owner = index
            .declaration_header(declaration)
            .and_then(|header| header.owner)
            .or_else(|| {
                index
                    .declaration_anchor(declaration)
                    .and_then(|anchor| anchor.owner)
            });
        owner.is_some_and(|owner| seen_classifiers.contains(&owner))
    };

    let mut frontier = inline_owners
        .iter()
        .filter_map(|&declaration| index.declaration_range(declaration))
        .collect::<Vec<_>>();
    let mut visited_ranges = frontier.iter().copied().collect::<HashSet<_>>();
    while !frontier.is_empty() {
        let in_frontier = |span: Span| -> bool {
            frontier
                .iter()
                .any(|range| span.lo >= range.lo && span.hi <= range.hi)
        };
        let mut discovered = Vec::new();
        let mut maybe_add = |declaration: DeclarationId| {
            if is_enclosing_sibling_function(declaration) && exact.insert(declaration) {
                discovered.push(declaration);
            }
        };
        for (&expr, call) in &info.resolved_calls {
            if file.expr_span(expr).is_some_and(in_frontier) {
                if let Some(declaration) = resolved_call_declaration(call) {
                    maybe_add(declaration);
                }
            }
        }
        for ((expr, _), operator) in &info.resolved_operator_calls {
            if file.expr_span(*expr).is_some_and(in_frontier) {
                if let Some(declaration) = resolved_call_declaration(&operator.call) {
                    maybe_add(declaration);
                }
            }
        }
        for ((stmt, _), operator) in &info.resolved_stmt_operator_calls {
            if file
                .stmt_spans
                .get(stmt.0 as usize)
                .copied()
                .is_some_and(in_frontier)
            {
                if let Some(declaration) = resolved_call_declaration(&operator.call) {
                    maybe_add(declaration);
                }
            }
        }
        for (&expr, super_call) in &info.resolved_super_calls {
            if file.expr_span(expr).is_some_and(in_frontier) {
                for declaration in [
                    super_call.stable_declaration,
                    super_call.property_declaration,
                ]
                .into_iter()
                .flatten()
                {
                    maybe_add(declaration);
                }
            }
        }
        for (&expr, lowering) in &info.expr_lowers {
            if file.expr_span(expr).is_some_and(in_frontier) {
                record_expr_lowering_declarations(lowering, &mut maybe_add);
            }
        }
        for (&stmt, lowering) in &info.stmt_lowers {
            if file
                .stmt_spans
                .get(stmt.0 as usize)
                .copied()
                .is_some_and(in_frontier)
            {
                record_stmt_lowering_declarations(lowering, &mut maybe_add);
            }
        }
        frontier = discovered
            .into_iter()
            .filter_map(|declaration| index.declaration_range(declaration))
            .filter(|range| visited_ranges.insert(*range))
            .collect();
    }

    let mut ordered = exact.into_iter().collect::<Vec<_>>();
    ordered.sort_unstable();
    ordered
}
