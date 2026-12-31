//! Stable module identities for declarations contributed by frontend plugins.

use crate::diag::Span;
use crate::fir::{
    DeclarationAnchor, DeclarationFlags as F, DeclarationId, DeclarationKind, DeclarationStub,
    LocalClassNameProvenance, SourceFileId, StreamedHeaderModule,
};
use crate::fx_hash::HashMap;
use crate::types::Visibility;

use crate::resolve::SymbolTable;

fn is_local(headers: &StreamedHeaderModule, id: DeclarationId) -> bool {
    headers
        .stub(id)
        .is_some_and(|s| s.flags.has(F::LOCAL_CLASS))
}

fn unused_sibling(
    headers: &StreamedHeaderModule,
    owner: DeclarationId,
    kind: DeclarationKind,
) -> u32 {
    (0..=u32::MAX)
        .rev()
        .find(|candidate| {
            !headers.owned_stubs(owner).any(|stub| {
                headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.kind == kind && anchor.sibling == *candidate)
            })
        })
        .expect("a declaration owner exhausted its structural ordinals")
}

fn add_stub(
    headers: &mut StreamedHeaderModule,
    (source, range): (SourceFileId, Span),
    owner: DeclarationId,
    (kind, sibling): (DeclarationKind, u32),
    name: Option<&str>,
    (visibility, flags): (Visibility, F),
) -> DeclarationId {
    let anchor = DeclarationAnchor {
        source,
        range,
        owner: Some(owner),
        kind,
        sibling,
    };
    let id = headers.declarations.intern(anchor);
    let lookup_name = name.map(|n| headers.lookup_names.intern(n));
    headers.push_stub(DeclarationStub {
        id,
        source,
        range,
        lookup_name,
        body: None,
        signature_inference: None,
        initialization_order: None,
        kind,
        visibility,
        flags,
    });
    id
}

/// Give declarations contributed by frontend plugins stable module identities before the temporary
/// collection table is projected into [`crate::fir::ResolvedModuleIndex`].
pub(crate) fn install_streamed_plugin_declarations(
    headers: &mut StreamedHeaderModule,
    table: &mut SymbolTable,
) {
    let companion_owners: HashMap<_, _> = table
        .classes
        .values()
        .filter_map(|c| {
            Some((
                c.companion_internal?,
                (c.stable_declaration?, SourceFileId::from_raw(c.source_file)),
            ))
        })
        .collect();
    let mut generated_owners: Vec<_> = table
        .classes
        .values()
        .filter(|c| {
            c.methods
                .values()
                .flatten()
                .any(|s| s.plugin_expression.is_some() && s.stable_declaration.is_none())
                || c.declared_props
                    .values()
                    .any(|p| p.plugin_declaration.is_some() && p.stable_declaration.is_none())
        })
        .map(|c| c.internal)
        .collect();
    generated_owners.sort_by(|left, right| left.path_cmp(*right));

    for internal in generated_owners {
        let stable_owner = table
            .class_by_type_name(internal)
            .and_then(|c| c.stable_declaration)
            .unwrap_or_else(|| {
                let &(outer, source) = companion_owners
                    .get(&internal)
                    .expect("a plugin-generated classifier must have a stable enclosing owner");
                let outer_is_local = is_local(headers, outer);
                let sr = (
                    source,
                    headers
                        .declarations
                        .anchor(outer)
                        .expect("a companion's enclosing owner must have a declaration anchor")
                        .range,
                );
                let sib = unused_sibling(headers, outer, DeclarationKind::Classifier);
                let comp_flags = F::default()
                    .with(
                        F::COMPANION
                            | F::SINGLETON
                            | F::FINAL
                            | F::CLASSIFIER_MEMBER
                            | F::COMPILER_GENERATED,
                        true,
                    )
                    .with(F::LOCAL_CLASS, outer_is_local);
                let kind = (DeclarationKind::Classifier, sib);
                let decl = add_stub(
                    headers,
                    sr,
                    outer,
                    kind,
                    Some("Companion"),
                    (Visibility::Public, comp_flags),
                );
                if outer_is_local {
                    headers.local_class_name_provenance.insert(
                        decl,
                        LocalClassNameProvenance {
                            source,
                            lexical_owner: Some(outer),
                            segments: vec!["Companion".to_owned()].into_boxed_slice(),
                            ordinal: None,
                            parents: Box::default(),
                        },
                    );
                }
                let ctor_flags = F::default()
                    .with(F::LOCAL_CLASS, outer_is_local)
                    .with(F::COMPILER_GENERATED, true);
                let ctor_kind = (DeclarationKind::Constructor, 0);
                let ctor = add_stub(
                    headers,
                    sr,
                    decl,
                    ctor_kind,
                    None,
                    (Visibility::Private, ctor_flags),
                );
                let generated = table
                    .class_by_type_name_mut(internal)
                    .expect("a generated companion's synthetic owner class must be in SymbolTable");
                generated.stable_declaration = Some(decl);
                generated.primary_constructor_declaration = Some(ctor);
                decl
            });
        let owner_is_local = is_local(headers, stable_owner);
        let oa = headers.declarations.anchor(stable_owner).expect(
            "the resolved stable owner of a generated class must have a declaration anchor",
        );
        let sr = (oa.source, oa.range);
        let class = table
            .class_by_type_name(internal)
            .expect("the generated class must be installed in SymbolTable");
        let mut method_plans = Vec::new();
        for name in &class.declared_callable_order {
            if let Some(overloads) = class.methods.get(name) {
                for (ordinal, sig) in overloads.iter().enumerate() {
                    if sig.plugin_expression.is_some() && sig.stable_declaration.is_none() {
                        method_plans.push((name.clone(), ordinal));
                    }
                }
            }
        }
        for (name, ordinal) in method_plans {
            let sig = table
                .class_by_type_name(internal)
                .expect("the generated class must remain in SymbolTable")
                .methods
                .get(&name)
                .and_then(|methods| methods.get(ordinal))
                .expect("a planned plugin callable must remain in its owner");
            let vis = sig.visibility;
            let flags = F::default()
                .with(F::INLINE, sig.is_inline())
                .with(F::FINAL, sig.is_final())
                .with(F::OVERRIDE, sig.is_override())
                .with(F::ABSTRACT, sig.is_abstract())
                .with(F::SUSPEND, sig.is_suspend())
                .with(F::OPERATOR, sig.is_operator())
                .with(F::INFIX, sig.is_infix())
                .with(F::LOCAL_CLASS, owner_is_local)
                .with(F::COMPILER_GENERATED, true);
            let sib = unused_sibling(headers, stable_owner, DeclarationKind::Function);
            let decl = add_stub(
                headers,
                sr,
                stable_owner,
                (DeclarationKind::Function, sib),
                Some(&name),
                (vis, flags),
            );
            table
                .class_by_type_name_mut(internal)
                .and_then(|c| c.methods.get_mut(&name))
                .and_then(|v| v.get_mut(ordinal))
                .expect("a planned plugin callable must remain in its owner")
                .stable_declaration = Some(decl);
        }

        // `declared_props` is unordered, so the identities are assigned in name order.
        let mut properties = table
            .class_by_type_name(internal)
            .into_iter()
            .flat_map(|class| class.declared_props.iter())
            .filter(|(_, property)| {
                property.plugin_declaration.is_some() && property.stable_declaration.is_none()
            })
            .map(|(name, property)| (name.clone(), property.visibility))
            .collect::<Vec<_>>();
        properties.sort_by(|left, right| left.0.cmp(&right.0));
        for (name, visibility) in properties {
            let flags = F::default()
                .with(F::FINAL, true)
                .with(F::OVERRIDE, true)
                .with(F::LOCAL_CLASS, owner_is_local)
                .with(F::COMPILER_GENERATED, true);
            let sibling = unused_sibling(headers, stable_owner, DeclarationKind::Property);
            let declaration = add_stub(
                headers,
                sr,
                stable_owner,
                (DeclarationKind::Property, sibling),
                Some(&name),
                (visibility, flags),
            );
            table
                .class_by_type_name_mut(internal)
                .and_then(|class| class.declared_props.get_mut(&name))
                .expect("a planned plugin property must remain in its owner")
                .stable_declaration = Some(declaration);
        }
    }
}
