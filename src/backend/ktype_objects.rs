//! `typeOf<T>()` as the stdlib's own `KTypeImpl(classifier, arguments, isMarkedNullable)`.
//!
//! kotlinc-wasm and kotlinc-native lower a `typeOf` whose type argument is fixed to ordinary
//! constructor calls on the stdlib's classes, so `classifier`, `isMarkedNullable`, `arguments`,
//! `equals`, `hashCode` and `toString` all come from the library. A target that asks for this
//! realizes each such call in place, after inline specialization has bound the type argument of a
//! reified parameter, and ahead of the emission closure, so the dependency inventory roots every
//! declaration the construction calls like any other call in the file.

use super::target_calls::TargetCallFacts;
use crate::fir::ExternalCallableId;
use crate::fx_hash::HashSet;
use crate::ir::{Callee, ExprId, IrCheckedSubstitution, IrConst, IrExpr, IrFile, IrIntrinsic};
use crate::resolve::KTypeConstruction;
use crate::types::{type_name, Ty, TyKind};

/// Replace each `typeOf` call of `ir` by the construction of the `KType` it names.
pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    let Some(construction) = facts.ktype_construction else {
        return Ok(());
    };
    let mut seen = HashSet::default();
    let mut roots = crate::ir::emitted_body_roots(ir);
    roots.extend(super::enums::emitted_use_roots(ir));
    for root in roots {
        for expression in crate::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let Some(ty) = type_of_argument(ir, facts, expression) else {
                continue;
            };
            if ty.mentions_ty_param() {
                // A reified parameter of an inline template stays for its call site's
                // specialization.
                continue;
            }
            let result = ir.checked_type(expression);
            let built = Builder {
                ir,
                construction,
                classifiers: facts.classifiers,
            }
            .ktype(ty)?;
            let replacement = ir.expr(built).clone();
            ir.exprs[expression as usize] = replacement;
            if let Some(result) = result {
                ir.set_logical_type(expression, result);
            }
        }
    }
    Ok(())
}

/// The type argument of `expression` when it is a call of `typeOf`.
fn type_of_argument(ir: &IrFile, facts: &TargetCallFacts<'_>, expression: ExprId) -> Option<Ty> {
    let IrExpr::Call { callee, args, .. } = ir.expr(expression) else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    match &**callee {
        Callee::Intrinsic {
            operation: IrIntrinsic::TypeOf { ty },
            ..
        } => Some(*ty),
        Callee::External {
            target,
            substitutions,
            ..
        } if facts.reflect_type_of_targets.contains(target) => {
            let [substitution] = substitutions.as_slice() else {
                return None;
            };
            Some(substitution.value)
        }
        _ => None,
    }
}

struct Builder<'a> {
    ir: &'a mut IrFile,
    construction: &'a KTypeConstruction,
    classifiers: &'a dyn super::BackendClassifierSource,
}

impl Builder<'_> {
    fn add(&mut self, expression: IrExpr, ty: Ty) -> ExprId {
        let id = self.ir.add_expr(expression);
        self.ir.set_logical_type(id, ty);
        id
    }

    /// `KTypeImpl(classifier, arguments, isMarkedNullable)` for `ty`.
    fn ktype(&mut self, ty: Ty) -> Result<ExprId, String> {
        let (inner, nullable) = match ty.kind() {
            TyKind::Nullable(inner) => (inner, true),
            TyKind::DefinitelyNotNull(inner) => return self.ktype(inner),
            _ => (ty, false),
        };
        let (classifier, arguments) = match inner.kind() {
            TyKind::TyParam(..) => {
                return Err("`typeOf` of a type parameter".into());
            }
            TyKind::Obj(name, arguments) => {
                if let Some(class) = self.ir.class_id_by_name(name) {
                    let class = &self.ir.classes[class as usize];
                    if class.is_local_class || class.is_anonymous_object {
                        return Err(format!(
                            "`typeOf` of `{}`, whose class has no qualified name",
                            name.render()
                        ));
                    }
                }
                let arguments = arguments
                    .iter()
                    .map(|argument| self.projection(*argument))
                    .collect::<Result<Vec<_>, _>>()?;
                (Ty::obj_name(name), arguments)
            }
            TyKind::Fun(signature) => {
                if signature.suspend {
                    return Err("`typeOf` of a suspend function type".into());
                }
                let arity = signature.params.len();
                let arguments = signature
                    .params
                    .iter()
                    .chain(std::iter::once(&signature.ret))
                    .map(|argument| self.invariant(*argument))
                    .collect::<Result<Vec<_>, _>>()?;
                (Ty::obj(&format!("kotlin/Function{arity}")), arguments)
            }
            _ => (inner, Vec::new()),
        };
        let _ = self.classifiers;
        let class_ty = Ty::obj("kotlin/reflect/KClass");
        let classifier = self.add(
            IrExpr::KClassLiteral {
                classifier: Some(classifier),
                value: None,
                type_argument: false,
            },
            class_ty,
        );
        let arguments = self.list(arguments);
        let nullable = self.add(IrExpr::Const(IrConst::Boolean(nullable)), Ty::Boolean);
        let ktype = &self.construction.ktype;
        let (internal, parameters, target) = (
            ktype.classifier,
            ktype.parameters.to_vec(),
            ktype.constructor,
        );
        Ok(self.add(
            IrExpr::New {
                internal,
                args: vec![classifier, arguments, nullable],
                ctor_params: Some(parameters.clone()),
                declared_params: Some(parameters.into_boxed_slice()),
                ctor_desc: None,
                external_target: Some(target),
                defaults: Box::new([]),
                default_prefix_count: 0,
            },
            Ty::obj("kotlin/reflect/KType"),
        ))
    }

    fn invariant(&mut self, argument: Ty) -> Result<ExprId, String> {
        let variance = self.variance("INVARIANT");
        let ty = self.ktype(argument)?;
        Ok(self.projection_of(variance, ty))
    }

    fn projection(&mut self, argument: Ty) -> Result<ExprId, String> {
        match argument.kind() {
            TyKind::StarProjection(_) => {
                let variance = self.null(Ty::nullable(Ty::obj("kotlin/reflect/KVariance")));
                let ty = self.null(Ty::nullable(Ty::obj("kotlin/reflect/KType")));
                Ok(self.projection_of(variance, ty))
            }
            TyKind::InProjection(argument) => {
                let variance = self.variance("IN");
                let ty = self.ktype(argument)?;
                Ok(self.projection_of(variance, ty))
            }
            TyKind::OutProjection(argument) => {
                let variance = self.variance("OUT");
                let ty = self.ktype(argument)?;
                Ok(self.projection_of(variance, ty))
            }
            _ => self.invariant(argument),
        }
    }

    fn null(&mut self, ty: Ty) -> ExprId {
        self.add(IrExpr::Const(IrConst::Null), ty)
    }

    fn variance(&mut self, entry: &str) -> ExprId {
        self.add(
            IrExpr::EnumEntry {
                classifier: type_name("kotlin/reflect/KVariance"),
                name: entry.into(),
                self_receiver: None,
            },
            Ty::obj("kotlin/reflect/KVariance"),
        )
    }

    /// `KTypeProjection(variance, type)`.
    fn projection_of(&mut self, variance: ExprId, ty: ExprId) -> ExprId {
        let projection = &self.construction.projection;
        let (internal, parameters, target) = (
            projection.classifier,
            projection.parameters.to_vec(),
            projection.constructor,
        );
        self.add(
            IrExpr::New {
                internal,
                args: vec![variance, ty],
                ctor_params: Some(parameters.clone()),
                declared_params: Some(parameters.into_boxed_slice()),
                ctor_desc: None,
                external_target: Some(target),
                defaults: Box::new([]),
                default_prefix_count: 0,
            },
            Ty::obj("kotlin/reflect/KTypeProjection"),
        )
    }

    /// The `List<KTypeProjection>` of `projections`.
    fn list(&mut self, projections: Vec<ExprId>) -> ExprId {
        let element = Ty::obj("kotlin/reflect/KTypeProjection");
        let list_ty = Ty::obj_args("kotlin/collections/List", &[element]);
        let (function, args) = match projections.len() {
            0 => (self.construction.empty_list.clone(), Vec::new()),
            1 => (self.construction.single_list.clone(), projections),
            _ => {
                let array = Ty::array(element);
                let vararg = self.add(
                    IrExpr::Vararg {
                        array_type: array,
                        spreads: vec![false; projections.len()],
                        elements: projections,
                        spreads_read_when_filled: Default::default(),
                    },
                    array,
                );
                (self.construction.list.clone(), vec![vararg])
            }
        };
        self.add(
            IrExpr::Call {
                callee: Box::new(external(
                    function.function,
                    function.instantiated(element),
                    list_ty,
                    element,
                )),
                dispatch_receiver: None,
                args,
            },
            list_ty,
        )
    }
}

/// A call of the generic stdlib function `target` whose one type parameter is `element`.
fn external(target: ExternalCallableId, params: Vec<Ty>, ret: Ty, element: Ty) -> Callee {
    Callee::External {
        delegated_forwarder: None,
        target,
        default_provider: None,
        params,
        ret,
        substitutions: vec![IrCheckedSubstitution {
            parameter: crate::fir::FirTypeParameterRef::External {
                callable: target,
                ordinal: 0,
            },
            reified: false,
            value: element,
            reified_runtime: element,
            additional_bounds: Vec::new(),
        }],
        defaults: Vec::new(),
        extension_receiver_parameter: None,
        operator: None,
    }
}
