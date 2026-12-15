//! The local delegated properties Kotlin metadata lists for each class and file facade.
//!
//! kotlinc records every local delegated property of a class (a top-level declaration's, of its
//! file facade) in `<v#N>` order, the order their reflected references are numbered in. Each has
//! at least its getter's reference, so the references common IR carries name them all.

use krusty::fx_hash::HashMap;

use krusty::fir::LocalDelegatedPropertyId;
use krusty::ir::{IrExpr, IrFile};
use krusty::metadata::local_properties::{LocalPropertyMeta, LocalPropertyTypeParameter};
use krusty::types::{Ty, TyKind, TypeName};

/// Each container's local delegated properties, in `<v#N>` order.
#[derive(Default)]
pub(crate) struct LocalDelegatedProperties {
    by_container: HashMap<TypeName, Vec<LocalPropertyMeta>>,
}

impl LocalDelegatedProperties {
    /// The local delegated properties `ir` references, by the class or facade declaring them, or
    /// `None` when a top-level one's source has no facade among `facades`.
    pub(crate) fn collect(
        ir: &IrFile,
        facades: &[crate::file_facades::FacadeClass],
    ) -> Option<Self> {
        let mut numbered: HashMap<
            TypeName,
            HashMap<LocalDelegatedPropertyId, (u32, LocalPropertyMeta)>,
        > = HashMap::default();
        for expression in &ir.exprs {
            let IrExpr::LocalPropertyReference(reference) = expression else {
                continue;
            };
            let container = match reference.class {
                Some(class) => class,
                None => super::super::module_calls::facade_for(reference.source, facades)?,
            };
            numbered
                .entry(container)
                .or_default()
                .entry(reference.declaration)
                .or_insert_with(|| {
                    (
                        reference.ordinal,
                        LocalPropertyMeta {
                            name: reference.name.to_string(),
                            ty: reference.property_type,
                            mutable: reference.mutable,
                            type_parameters: local_type_parameters(
                                reference.property_type,
                                &reference.type_parameters,
                            ),
                        },
                    )
                });
        }
        let by_container = numbered
            .into_iter()
            .map(|(container, properties)| {
                let mut properties = properties.into_iter().collect::<Vec<_>>();
                properties.sort_by_key(|&(_, (ordinal, _))| ordinal);
                let properties = properties.into_iter().map(|(_, (_, property))| property);
                (container, properties.collect())
            })
            .collect();
        Some(Self { by_container })
    }

    /// `container`'s local delegated properties, in `<v#N>` order.
    ///
    pub(crate) fn of(&self, container: TypeName) -> &[LocalPropertyMeta] {
        self.by_container.get(&container).map_or(&[], Vec::as_slice)
    }
}

fn local_type_parameters(
    ty: Ty,
    declared: &[krusty::ir::IrTypeParameter],
) -> Vec<LocalPropertyTypeParameter> {
    fn collect(
        ty: Ty,
        declared: &[krusty::ir::IrTypeParameter],
        out: &mut Vec<LocalPropertyTypeParameter>,
    ) {
        match ty.kind() {
            TyKind::TyParam(name, bound) => {
                if !out.iter().any(|parameter| parameter.semantic_name == name) {
                    let reified = declared.iter().any(|parameter| {
                        parameter.semantic_name == name.as_str() && parameter.reified
                    });
                    out.push(LocalPropertyTypeParameter {
                        source_name: krusty::types::type_parameter_source_name(name.as_str())
                            .to_owned(),
                        semantic_name: name.to_owned().to_string(),
                        upper_bound: bound,
                        reified,
                    });
                    collect(bound, declared, out);
                }
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner) => collect(inner, declared, out),
            TyKind::StarProjection(_) => {}
            TyKind::Obj(_, arguments) => {
                for &argument in arguments {
                    collect(argument, declared, out);
                }
            }
            TyKind::Fun(signature) => {
                for &parameter in &signature.params {
                    collect(parameter, declared, out);
                }
                collect(signature.ret, declared, out);
            }
            _ => {}
        }
    }

    let mut parameters = Vec::new();
    collect(ty, declared, &mut parameters);
    parameters
}
