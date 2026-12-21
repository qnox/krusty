//! A cast target as kotlinc's IR renderer spells it in `null cannot be cast to non-null type …`.
//!
//! Every backend that raises that NullPointerException renders the same way. They differ only on
//! where a top-level function lives: the JVM places one in a file facade, while a target without
//! facades keeps it in its package. So the caller supplies that owner. The JVM message is
//! `IrType.render()`, which writes the root package as `<root>`, so a root-package classifier or
//! type-parameter owner reads `<root>.Name` there; the native runtime message omits that prefix.

use super::IrFile;
use crate::ast::TypeRef;
use crate::spelling::Spelled;
use crate::types::{Ty, TyKind, TyParamName, TypeName};

/// The parameter names a cast target's function types were written with, mirroring the target
/// type's argument tree node for node (`(a: Int) -> Unit` names the `Int` occurrence `a`). The
/// checker records it from the written type; the message renderer prints each name as
/// `@[ParameterName(name = "a")]` before its occurrence, as kotlinc's IR renderer does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CastParameterNames {
    pub name: Option<Box<str>>,
    pub args: Vec<CastParameterNames>,
    /// At a typealias use: the names of the arguments as the use wrote them, in the alias's own
    /// parameter order. Empty elsewhere.
    pub alias_args: Vec<CastParameterNames>,
}

impl CastParameterNames {
    /// Whether no occurrence at or below this node carries a name.
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.args.iter().all(Self::is_empty)
            && self.alias_args.iter().all(Self::is_empty)
    }

    /// The same names `index` argument levels down: the node itself names nothing.
    pub fn below(self, index: usize) -> Self {
        let mut args = vec![Self::default(); index];
        args.push(self);
        Self {
            args,
            ..Self::default()
        }
    }

    /// The parameter names `written` spells for the function types inside the checked `checked`,
    /// node for node. A typealias use takes the names its selected expansion spelled, and the
    /// use's own arguments take the places of the alias's formals. A written node whose argument
    /// count differs from its checked type's records nothing below it.
    pub fn of_written(written: &TypeRef, checked: Ty, source: &WrittenNameSource<'_>) -> Self {
        let mut node = Self {
            name: (source.name_at)(written.span.lo),
            ..Self::default()
        };
        let checked = stripped_cast_target(checked);
        if let Some(alias) = (source.alias_at)(written) {
            // The type each formal took at the use, found where the expansion mentions it.
            let mut bound = vec![None; alias.formals.len()];
            let mut expanded = Self::of_alias(
                &alias,
                alias.expansion,
                &alias.spelling,
                (written, checked),
                &mut bound,
                source,
            );
            expanded.name = node.name;
            expanded.alias_args = bound
                .into_iter()
                .zip(&written.targs)
                .map(|(bound, argument)| {
                    bound
                        .map(|checked| Self::of_written(argument, checked, source))
                        .unwrap_or_default()
                })
                .collect();
            return expanded;
        }
        let (written_arguments, checked_arguments): (Vec<&TypeRef>, Vec<Ty>) = match checked.kind()
        {
            TyKind::Fun(signature) => (
                written
                    .fun_params
                    .iter()
                    .chain(written.arg.as_deref())
                    .collect(),
                function_type_arguments(signature),
            ),
            TyKind::Obj(_, types) => (written.targs.iter().collect(), types.to_vec()),
            _ => return node,
        };
        if written_arguments.len() != checked_arguments.len() {
            return node;
        }
        node.args = written_arguments
            .into_iter()
            .zip(checked_arguments)
            .map(|(written_argument, checked_argument)| {
                let mut child = Self::of_written(written_argument, checked_argument, source);
                // An extension function type's receiver starts where the whole type does, so the
                // name recorded at that offset is the type's own.
                if written_argument.span.lo == written.span.lo {
                    child.name = None;
                }
                child
            })
            .collect();
        node
    }

    /// The names of `checked`, a use of `alias` written as `written`, by walking the alias's
    /// expansion beside its recorded spelling. Where the expansion has a formal, the use's
    /// corresponding argument supplies the subtree.
    fn of_alias(
        alias: &SelectedAliasShape,
        expansion: Ty,
        spelling: &Spelled,
        (written, checked): (&TypeRef, Ty),
        bound: &mut [Option<Ty>],
        source: &WrittenNameSource<'_>,
    ) -> Self {
        let name = spelling.parameter_name.clone();
        if let TyKind::TyParam(formal, _) = stripped_cast_target(expansion).kind() {
            let position = alias
                .formals
                .iter()
                .position(|candidate| TyParamName::from(candidate) == formal);
            if let Some(slot) = position.and_then(|position| bound.get_mut(position)) {
                slot.get_or_insert(checked);
            }
            let mut names = position
                .and_then(|position| written.targs.get(position))
                .map(|argument| Self::of_written(argument, checked, source))
                .unwrap_or_default();
            names.name = name;
            return names;
        }
        let mut node = Self {
            name,
            ..Self::default()
        };
        let (expanded_arguments, checked_arguments): (Vec<Ty>, Vec<Ty>) = match (
            stripped_cast_target(expansion).kind(),
            stripped_cast_target(checked).kind(),
        ) {
            (TyKind::Fun(expanded), TyKind::Fun(checked)) => (
                function_type_arguments(expanded),
                function_type_arguments(checked),
            ),
            (TyKind::Obj(_, expanded), TyKind::Obj(_, checked)) => {
                (expanded.to_vec(), checked.to_vec())
            }
            _ => return node,
        };
        if expanded_arguments.len() != checked_arguments.len() {
            return node;
        }
        let none = Spelled::default();
        node.args = expanded_arguments
            .into_iter()
            .zip(checked_arguments)
            .enumerate()
            .map(|(position, (expanded, checked))| {
                Self::of_alias(
                    alias,
                    expanded,
                    spelling.args.get(position).unwrap_or(&none),
                    (written, checked),
                    bound,
                    source,
                )
            })
            .collect();
        node
    }
}

/// Where the names of a written type come from: the name recorded at an occurrence's start
/// offset, and the typealias a written reference selected.
pub struct WrittenNameSource<'a> {
    pub name_at: &'a dyn Fn(u32) -> Option<Box<str>>,
    pub alias_at: &'a dyn Fn(&TypeRef) -> Option<SelectedAliasShape>,
}

/// The expansion a selected typealias use applies: its formals, the expansion over them, and the
/// spelling its right-hand side recorded.
pub struct SelectedAliasShape {
    pub formals: Vec<String>,
    pub expansion: Ty,
    pub spelling: Spelled,
}

impl From<crate::libraries::AliasExpansion> for SelectedAliasShape {
    fn from(alias: crate::libraries::AliasExpansion) -> Self {
        Self {
            formals: alias.formals,
            expansion: alias.expansion,
            spelling: alias.expansion_spelling,
        }
    }
}

/// `ty` without the wrappers that never change which type's arguments a cast names.
fn stripped_cast_target(ty: Ty) -> Ty {
    let mut stripped = ty;
    while let TyKind::Nullable(inner)
    | TyKind::PlatformNullable(inner)
    | TyKind::MutabilityFlexible(inner)
    | TyKind::DefinitelyNotNull(inner) = stripped.kind()
    {
        stripped = inner;
    }
    stripped
}

/// A function type's value parameters, then its result: the occurrences a written function type
/// names, in order.
fn function_type_arguments(signature: &crate::types::FnSig) -> Vec<Ty> {
    signature
        .params
        .iter()
        .copied()
        .chain([signature.ret])
        .collect()
}

impl IrFile {
    /// Render `ty` for a null-cast message. `top_level_owner` names the owner of a function that
    /// has no dispatch receiver, and `None` leaves such a function unqualified.
    /// `qualify_root_classifier` selects the IR renderer's `<root>.Type` spelling.
    pub fn rendered_cast_target(
        &self,
        ty: Ty,
        names: Option<&CastParameterNames>,
        top_level_owner: &dyn Fn(u32) -> Option<TypeName>,
        qualify_root_classifier: bool,
    ) -> String {
        let child = |position: usize| names.and_then(|names| names.args.get(position));
        let arguments = |arguments: &mut dyn Iterator<Item = Ty>| {
            let rendered: Vec<String> = arguments
                .enumerate()
                .map(|(position, argument)| {
                    let rendered = self.rendered_cast_target(
                        argument,
                        child(position),
                        top_level_owner,
                        qualify_root_classifier,
                    );
                    match child(position).and_then(|names| names.name.as_deref()) {
                        Some(name) => format!("@[ParameterName(name = \"{name}\")] {rendered}"),
                        None => rendered,
                    }
                })
                .collect();
            if rendered.is_empty() {
                String::new()
            } else {
                format!("<{}>", rendered.join(", "))
            }
        };
        match ty.kind() {
            TyKind::Unit => "kotlin.Unit".to_string(),
            TyKind::Nothing => "kotlin.Nothing".to_string(),
            TyKind::Null => "kotlin.Nothing?".to_string(),
            TyKind::Error => "<error>".to_string(),
            TyKind::Pending | TyKind::Var(..) => "<pending>".to_string(),
            TyKind::Obj(name, types) => format!(
                "{}{}",
                rendered_owner(name, qualify_root_classifier),
                arguments(&mut types.iter().copied())
            ),
            TyKind::Nullable(inner) => format!(
                "{}?",
                self.rendered_cast_target(inner, names, top_level_owner, qualify_root_classifier)
            ),
            TyKind::PlatformNullable(inner) | TyKind::MutabilityFlexible(inner) => {
                self.rendered_cast_target(inner, names, top_level_owner, qualify_root_classifier)
            }
            TyKind::InProjection(inner) => format!(
                "in {}",
                self.rendered_cast_target(inner, names, top_level_owner, qualify_root_classifier)
            ),
            TyKind::OutProjection(inner) => format!(
                "out {}",
                self.rendered_cast_target(inner, names, top_level_owner, qualify_root_classifier)
            ),
            TyKind::StarProjection(_) => "*".to_string(),
            // IR spells a raw Java occurrence by its lower bound, whose argument is the erasure.
            TyKind::RawProjection(inner) => {
                self.rendered_cast_target(inner, names, top_level_owner, qualify_root_classifier)
            }
            TyKind::DefinitelyNotNull(inner) => format!(
                "{{{} & Any}}",
                self.rendered_cast_target(inner, names, top_level_owner, qualify_root_classifier)
            ),
            TyKind::Intersection(parts) => parts
                .iter()
                .map(|part| {
                    self.rendered_cast_target(*part, None, top_level_owner, qualify_root_classifier)
                })
                .collect::<Vec<_>>()
                .join(" & "),
            // A cast never names a capture: it checks against the bound the capture erases to.
            TyKind::Captured(_, bounds) => self.rendered_cast_target(
                bounds.upper,
                None,
                top_level_owner,
                qualify_root_classifier,
            ),
            TyKind::TyParam(name, _) => self.rendered_type_parameter(
                name.as_str(),
                top_level_owner,
                qualify_root_classifier,
            ),
            TyKind::Fun(signature) => format!(
                "{}{}{}{}",
                if signature.has_receiver {
                    "@[ExtensionFunctionType] "
                } else {
                    ""
                },
                if signature.suspend {
                    "kotlin.coroutines.SuspendFunction"
                } else {
                    "kotlin.Function"
                },
                signature.params.len(),
                arguments(&mut signature.params.iter().copied().chain([signature.ret]))
            ),
        }
    }

    /// Render one declaration-owned type parameter through its recorded semantic identity. The
    /// opaque identity is only compared; its coordinates are never parsed back into an owner.
    fn rendered_type_parameter(
        &self,
        identity: &str,
        top_level_owner: &dyn Fn(u32) -> Option<TypeName>,
        qualify_root: bool,
    ) -> String {
        let source = crate::types::type_parameter_source_name(identity);
        if let Some((&function, _)) = self
            .signatures
            .iter()
            .filter(|(_, signature)| {
                signature
                    .type_params
                    .iter()
                    .any(|parameter| parameter.semantic_name == identity)
            })
            .min_by_key(|(function, _)| *function)
        {
            let declaration = &self.functions[function as usize];
            let name = self
                .vc_declared_sigs
                .get(&function)
                .map_or(declaration.name.as_str(), |(name, _, _)| name.as_str());
            return match declaration
                .dispatch_receiver
                .or_else(|| top_level_owner(function))
            {
                Some(owner) => {
                    format!("{source} of {}.{name}", rendered_owner(owner, qualify_root))
                }
                None => format!("{source} of {name}"),
            };
        }
        if let Some((owner, _)) = self.class_signatures().find(|(_, signature)| {
            signature
                .type_params
                .iter()
                .any(|parameter| parameter.semantic_name == identity)
        }) {
            return format!("{source} of {}", rendered_owner(owner, qualify_root));
        }
        source.to_string()
    }
}

fn rendered_owner(owner: TypeName, qualify_root: bool) -> String {
    let rendered = owner.render().replace(['/', '$'], ".");
    if qualify_root && owner.package_matches("") {
        format!("<root>.{rendered}")
    } else {
        rendered
    }
}

#[cfg(test)]
mod definitely_non_null_tests {
    use crate::ir::{IrFile, IrFunction, IrGenericSig, IrTypeParameter};
    use crate::types::{type_name, Ty, TyKind, TypeVariance};

    #[test]
    fn definitely_non_null_cast_target_renders_kotlinc_braces() {
        let mut ir = IrFile::default();
        let fid = ir.add_fun(IrFunction {
            name: "test".into(),
            params: vec![],
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![],
        });
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let non_null_any = Ty::obj("kotlin/Any");
        let t_semantic = crate::types::declaration_type_parameter(0, 0, fid, 0, "T");
        let u_semantic = crate::types::declaration_type_parameter(0, 0, fid, 1, "U");
        ir.signatures.insert(
            fid,
            IrGenericSig {
                type_params: vec![
                    IrTypeParameter {
                        name: "T".into(),
                        semantic_name: t_semantic.into(),
                        reified: false,
                        variance: TypeVariance::Invariant,
                        bounds: vec![(nullable_any, false)],
                        captured_from_enclosing: false,
                        erased_upper_bound: None,
                    },
                    IrTypeParameter {
                        name: "U".into(),
                        semantic_name: u_semantic.into(),
                        reified: false,
                        variance: TypeVariance::Invariant,
                        bounds: vec![(non_null_any, false)],
                        captured_from_enclosing: false,
                        erased_upper_bound: None,
                    },
                ],
                params: vec![],
                ret: None,
                supers: vec![],
            },
        );
        let owner = |_: u32| Some(type_name("TestKt"));
        let dnn = Ty::from(TyKind::DefinitelyNotNull(Ty::ty_param(
            t_semantic,
            nullable_any,
        )));
        let non_null = Ty::ty_param(u_semantic, non_null_any);
        assert_eq!(
            ir.rendered_cast_target(dnn, None, &owner, true),
            "{T of <root>.TestKt.test & Any}"
        );
        assert_eq!(
            ir.rendered_cast_target(non_null, None, &owner, true),
            "U of <root>.TestKt.test"
        );
    }
}
