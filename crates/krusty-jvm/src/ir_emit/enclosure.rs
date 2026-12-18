//! The scope a local, anonymous or generated class is declared in, realized as the JVM class and
//! method its `EnclosingMethod` names.

use krusty::ir::IrFile;
use krusty::types::{Ty, TypeName};

mod inline_source_origin;

pub(super) use inline_source_origin::{start_inline_class_source_map, InlineClassOrigin};

use super::{
    class_ctor_jvm_tys, function_descriptor, is_jvm_interface, jvm_tys, method_descriptor,
    secondary_prefix_jvm_tys, static_storage,
};

/// A local, anonymous or generated class's `EnclosingMethod`: the JVM class its scope belongs to,
/// and the method when that scope is one, as `(name, descriptor)`. kotlinc's rule: a function (a
/// local function being its own, a suspend lambda's class its `invokeSuspend`) names itself; a
/// top-level property initializer names the file
/// facade with no method; a classifier's initializer names its primary `<init>`, or no method when
/// the classifier's storage is static (an object, or a companion whose fields its outer class
/// holds, and so its outer class).
pub(crate) fn class_enclosure(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    c: &krusty::ir::IrClass,
    facade: &str,
) -> Option<(String, Option<(String, String)>)> {
    let enclosure = c.enclosure?;
    let (owner, method) = scope_enclosure(ir, override_results, enclosure, facade)?;
    let method = declared_in_default_wrapper(ir, c.fq_name, enclosure, &owner).or(method);
    Some((owner, method))
}

pub(crate) fn is_declared_in_function_default_wrapper(
    ir: &IrFile,
    target: TypeName,
    enclosure: krusty::ir::IrEnclosure,
    fid: u32,
) -> bool {
    let Some(defaults) = ir.declared_param_defaults(fid) else {
        return false;
    };
    defaults_reference_class(ir, defaults, target, enclosure)
}

fn declared_in_default_wrapper(
    ir: &IrFile,
    target: TypeName,
    enclosure: krusty::ir::IrEnclosure,
    owner: &str,
) -> Option<(String, String)> {
    let mut current = enclosure;
    while let krusty::ir::IrEnclosure::Lambda(lambda_fn) = current {
        current = *ir.lambda_enclosures.get(&lambda_fn)?;
    }
    match current {
        krusty::ir::IrEnclosure::Function(fid) => {
            if !is_declared_in_function_default_wrapper(ir, target, enclosure, fid) {
                return None;
            }
            Some(super::method_defaults::default_stub_method(ir, fid, owner))
        }
        krusty::ir::IrEnclosure::Constructor { class, ordinal } => {
            let declaration = ir.classes.get(class as usize)?;
            let defaults = if ordinal == 0 {
                crate::default_wrappers::primary_constructor(ir, declaration)?
            } else {
                let constructor = declaration.secondary_ctors.get((ordinal - 1) as usize)?;
                crate::default_wrappers::secondary_constructor(constructor)?
            };
            if !defaults_reference_class(ir, defaults, target, enclosure) {
                return None;
            }
            constructor_default_stub_method(ir, declaration, ordinal)
        }
        _ => None,
    }
}

fn constructor_enclosure_params(
    ir: &IrFile,
    declaration: &krusty::ir::IrClass,
    ordinal: u32,
) -> (Vec<Ty>, usize) {
    let (mut parameters, real_param_count) = if ordinal == 0 {
        let parameters = class_ctor_jvm_tys(ir, declaration);
        let real_param_count = parameters
            .len()
            .saturating_sub(declaration.constructor_prefix_count as usize);
        (parameters, real_param_count)
    } else {
        let constructor = declaration
            .secondary_ctors
            .get(ordinal.saturating_sub(1) as usize)
            .unwrap_or_else(|| panic!("constructor enclosure has no declared constructor"));
        let mut parameters = secondary_prefix_jvm_tys(ir, declaration, constructor);
        let real_param_count = constructor.params.len();
        parameters.extend(jvm_tys(&constructor.params));
        (parameters, real_param_count)
    };
    if declaration.is_enum {
        parameters.splice(0..0, [Ty::String, Ty::Int]);
    }
    (parameters, real_param_count)
}

fn constructor_default_stub_method(
    ir: &IrFile,
    declaration: &krusty::ir::IrClass,
    ordinal: u32,
) -> Option<(String, String)> {
    let (mut parameters, real_param_count) = constructor_enclosure_params(ir, declaration, ordinal);
    parameters.extend(std::iter::repeat_n(
        Ty::Int,
        super::default_mask_count(real_param_count),
    ));
    parameters.push(Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker"));
    Some((
        "<init>".to_string(),
        method_descriptor(&parameters, Ty::Unit),
    ))
}

fn unwrap_lambda_enclosure(
    ir: &IrFile,
    enclosure: Option<krusty::ir::IrEnclosure>,
) -> Option<krusty::ir::IrEnclosure> {
    let mut current = enclosure?;
    while let krusty::ir::IrEnclosure::Lambda(lambda_fn) = current {
        current = *ir.lambda_enclosures.get(&lambda_fn)?;
    }
    Some(current)
}

fn defaults_reference_class(
    ir: &IrFile,
    defaults: &[Option<krusty::ir::ExprId>],
    target: TypeName,
    enclosure: krusty::ir::IrEnclosure,
) -> bool {
    let unwrapped_target_enclosure = unwrap_lambda_enclosure(ir, Some(enclosure));
    let mut pending: Vec<krusty::ir::ExprId> = defaults.iter().flatten().copied().collect();
    let mut seen_exprs = krusty::fx_hash::HashSet::default();
    let mut seen_fns = krusty::fx_hash::HashSet::default();
    let matches_target_or_subclass = |mut candidate: TypeName| -> bool {
        let mut depth = 0;
        loop {
            if candidate == target {
                return true;
            }
            let Some(cid) = ir.class_id_by_name(candidate) else {
                return false;
            };
            let class = &ir.classes[cid as usize];
            if unwrap_lambda_enclosure(ir, class.enclosure) != unwrapped_target_enclosure
                || depth > ir.classes.len()
            {
                return false;
            }
            candidate = class.superclass;
            depth += 1;
        }
    };
    while let Some(expr) = pending.pop() {
        if !seen_exprs.insert(expr) {
            continue;
        }
        if ir
            .callable_reference_names
            .get(&expr)
            .is_some_and(|&name| matches_target_or_subclass(name))
        {
            return true;
        }
        match &ir.exprs[expr as usize] {
            krusty::ir::IrExpr::New { internal, .. } if matches_target_or_subclass(*internal) => {
                return true;
            }
            krusty::ir::IrExpr::StaticInstance { ty, .. }
                if matches_target_or_subclass(ir.classes[*ty as usize].fq_name) =>
            {
                return true;
            }
            krusty::ir::IrExpr::SingletonValue { classifier }
                if matches_target_or_subclass(*classifier) =>
            {
                return true;
            }
            krusty::ir::IrExpr::Lambda {
                impl_fn,
                inline_body,
                ..
            } => {
                if ir
                    .lambda_class_names
                    .get(impl_fn)
                    .is_some_and(|&name| matches_target_or_subclass(name))
                {
                    return true;
                }
                if seen_fns.insert(*impl_fn) {
                    if let Some(body) = ir.functions.get(*impl_fn as usize).and_then(|f| f.body) {
                        pending.push(body);
                    }
                }
                if let Some(body) = inline_body {
                    pending.push(*body);
                }
            }
            _ => {}
        }
        krusty::ir::for_each_child(&ir.exprs, expr, &mut |child| pending.push(child));
    }
    false
}

/// The scope the lambda implemented by `function` is written in, realized as for a class it
/// declares: a lambda is no scope of its own, so this is the scope around it.
pub(crate) fn lambda_body_enclosure(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    function: krusty::ir::FunId,
    facade: &str,
) -> Option<(String, Option<(String, String)>)> {
    let mut scopes = ir
        .callable_reference_enclosures
        .iter()
        .filter(|(&node, _)| {
            matches!(ir.exprs.get(node as usize), Some(krusty::ir::IrExpr::Lambda { impl_fn, .. }) if *impl_fn == function)
        })
        .map(|(_, &scope)| scope);
    let scope = scopes.next()?;
    if !scopes.all(|other| other == scope) {
        return None;
    }
    scope_enclosure(ir, override_results, scope, facade)
}

/// Resolve a source property's accessor role to the exact finalized IR function the JVM emits.
///
/// Common IR keeps the semantic property identity and side. The finalized layout is the JVM
/// boundary that chooses its physical accessor function; consumers must share that decision rather
/// than reconstructing an accessor from its spelling.
pub(crate) fn property_accessor_function(
    ir: &IrFile,
    property: krusty::fir::PropertyId,
    is_setter: bool,
) -> krusty::ir::FunId {
    assert!(
        ir.local_property_layouts.contains_key(&property),
        "property accessor enclosure has no finalized property realization"
    );
    realized_property_accessor(ir, property, is_setter)
        .unwrap_or_else(|| panic!("source accessor enclosure has no emitted accessor"))
}

/// [`property_accessor_function`] for a caller that has no use for a property its file does not
/// realize, or an accessor that is not emitted.
pub(crate) fn realized_property_accessor(
    ir: &IrFile,
    property: krusty::fir::PropertyId,
    is_setter: bool,
) -> Option<krusty::ir::FunId> {
    match ir.local_property_layouts.get(&property)? {
        krusty::ir::IrLocalPropertyLayout::TopLevelStorage { getter, setter, .. }
        | krusty::ir::IrLocalPropertyLayout::Member { getter, setter, .. } => {
            if is_setter {
                *setter
            } else {
                *getter
            }
        }
        krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. }
        | krusty::ir::IrLocalPropertyLayout::MemberExtension { getter, setter, .. } => {
            if is_setter {
                *setter
            } else {
                Some(*getter)
            }
        }
    }
}

/// Start the identity source map kotlinc writes for a class whose nearest enclosing function is
/// `inline` (`visitSMAP(…, intoInline = true)`), or which is a call-site copy of such a class:
/// code inlining that function copies the class and maps its lines through it. A class one
/// function further in carries none, and neither does one declared in another class's
/// constructor, initializer or body, whose code is that class's.
pub(super) fn start_inline_body_source_map(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    class: &krusty::ir::IrClass,
    facade: &str,
    writer: &mut krusty::jvm::classfile::ClassWriter,
) -> Option<InlineClassOrigin> {
    let specialized = class
        .methods
        .iter()
        .copied()
        .find(|method| ir.specialized_functions.contains_key(method));
    let declared_in_class_code = matches!(
        class.enclosure,
        Some(
            krusty::ir::IrEnclosure::Constructor { .. }
                | krusty::ir::IrEnclosure::ClassInitializer(_)
                | krusty::ir::IrEnclosure::Classifier(_)
        )
    );
    let in_inline_body = !declared_in_class_code
        && enclosing_functions(ir, class.enclosure)
            .next()
            .is_some_and(|(function, _)| ir.inline_fns.contains(&function));
    (specialized.is_some() || in_inline_body).then(|| {
        start_inline_class_source_map(ir, override_results, class, specialized, facade, writer)
    })
}

/// Write a generated continuation's enclosing method and, for an inline body, identity source map.
pub(super) fn write_continuation_enclosure(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    class: &krusty::ir::IrClass,
    facade: &str,
    writer: &mut krusty::jvm::classfile::ClassWriter,
    metadata: Option<&crate::suspend::ContinuationMetadata>,
) {
    let Some(metadata) = metadata else { return };
    writer.set_enclosing_method(
        &metadata.enclosing_class,
        &metadata.enclosing_method,
        &metadata.enclosing_descriptor,
    );
    // Inlining copies a continuation of an inline function and maps its lines through this class.
    if metadata
        .enclosing_function
        .is_some_and(|function| ir.inline_fns.contains(&function))
    {
        start_inline_class_source_map(ir, override_results, class, None, facade, writer);
    }
}

/// Whether `class` is declared in an `inline` function's scope, however deeply (kotlinc's
/// `inInlineFunctionScope`, which makes such a local class public). Inlining copies the class's
/// construction into each call site, which may live in another package; the class itself stays in
/// the function's package.
pub(crate) fn in_inline_function_scope(ir: &IrFile, class: &krusty::ir::IrClass) -> bool {
    enclosing_functions(ir, class.enclosure).any(|(function, _)| ir.inline_fns.contains(&function))
}

/// The functions whose bodies `enclosure` lies in, innermost first, each with the class it is a
/// member of. A lambda, constructor, initializer or classifier passes through to the scope it is
/// written in; a class member continues with its class's own enclosure. The walk ends at the file,
/// at a top-level function, or at an accessor the file does not realize.
pub(crate) fn enclosing_functions(
    ir: &IrFile,
    mut enclosure: Option<krusty::ir::IrEnclosure>,
) -> impl Iterator<Item = (krusty::ir::FunId, Option<TypeName>)> + '_ {
    use krusty::ir::IrEnclosure;
    std::iter::from_fn(move || loop {
        let function = match enclosure.take()? {
            IrEnclosure::Function(function) | IrEnclosure::VersionWrapper { function, .. } => {
                function
            }
            IrEnclosure::PropertyAccessor { property, setter } => {
                realized_property_accessor(ir, property, setter)?
            }
            IrEnclosure::Lambda(function) => {
                enclosure = ir.lambda_enclosures.get(&function).copied();
                continue;
            }
            IrEnclosure::Constructor { class, .. }
            | IrEnclosure::ClassInitializer(class)
            | IrEnclosure::Classifier(class) => {
                enclosure = ir.classes[class as usize].enclosure;
                continue;
            }
            IrEnclosure::File => return None,
        };
        let owner = ir.functions[function as usize]
            .dispatch_receiver
            .or_else(|| {
                ir.classes
                    .iter()
                    .find(|class| class.methods.contains(&function))
                    .map(|class| class.fq_name)
            });
        enclosure = owner.and_then(|owner| {
            ir.classes
                .iter()
                .find(|class| class.fq_name == owner)
                .and_then(|class| class.enclosure)
        });
        return Some((function, owner));
    })
}

pub(crate) fn scope_enclosure(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    enclosure: krusty::ir::IrEnclosure,
    facade: &str,
) -> Option<(String, Option<(String, String)>)> {
    match enclosure {
        krusty::ir::IrEnclosure::Function(function) => {
            function_enclosure(ir, override_results, function, facade)
        }
        krusty::ir::IrEnclosure::VersionWrapper { function, wrapper } => {
            let (owner, _) = function_enclosure(ir, override_results, function, facade)?;
            let kept = &ir
                .facts(function)
                .version_wrappers
                .get(wrapper as usize)?
                .kept;
            let parameters = super::jvm_function_params(ir, function);
            let kept_tys = kept
                .iter()
                .map(|&parameter| parameters[parameter])
                .collect::<Vec<_>>();
            let result = super::jvm_declared_ty(&override_results.physical_result(ir, function));
            let file_class = ir.functions[function as usize].dispatch_receiver.is_none()
                && !ir
                    .classes
                    .iter()
                    .any(|class| class.methods.contains(&function));
            let name =
                crate::value_classes::member_names::overload_name(ir, function, kept, file_class);
            Some((owner, Some((name, method_descriptor(&kept_tys, result)))))
        }
        // A suspend lambda realized as a class of its own became `Function` when its class was
        // declared; any other lambda belongs to the scope it is written in.
        krusty::ir::IrEnclosure::Lambda(function) => scope_enclosure(
            ir,
            override_results,
            *ir.lambda_enclosures.get(&function)?,
            facade,
        ),
        krusty::ir::IrEnclosure::PropertyAccessor {
            property,
            setter: is_setter,
        } => function_enclosure(
            ir,
            override_results,
            property_accessor_function(ir, property, is_setter),
            facade,
        ),
        krusty::ir::IrEnclosure::Constructor { class, ordinal } => {
            let declaration = &ir.classes[class as usize];
            let (parameters, _) = constructor_enclosure_params(ir, declaration, ordinal);
            Some((
                declaration.fq_name(),
                Some((
                    "<init>".to_string(),
                    method_descriptor(&parameters, Ty::Unit),
                )),
            ))
        }
        krusty::ir::IrEnclosure::File => Some((facade.to_string(), None)),
        krusty::ir::IrEnclosure::Classifier(class) => {
            Some((ir.classes[class as usize].fq_name(), None))
        }
        krusty::ir::IrEnclosure::ClassInitializer(class_id) => {
            let class = &ir.classes[class_id as usize];
            if class.is_companion {
                let outer = ir
                    .classes
                    .iter()
                    .find(|outer| outer.companion_class == Some(class.fq_name))?;
                let holder = if is_jvm_interface(outer)
                    && !crate::companion::outer_runs_companion_initializer(
                        ir,
                        outer,
                        class_id,
                        |_| false,
                    ) {
                    class
                } else {
                    outer
                };
                return Some((holder.fq_name(), None));
            }
            if static_storage(ir, class) {
                return Some((class.fq_name(), None));
            }
            // An enum entry's class initializes its body through its `(String, int)V` constructor,
            // which it declares with no primary constructor of its own.
            if class.is_enum_entry {
                let descriptor = method_descriptor(&[Ty::String, Ty::Int], Ty::Unit);
                return Some((class.fq_name(), Some(("<init>".to_string(), descriptor))));
            }
            class.has_primary_ctor.then(|| {
                let descriptor = method_descriptor(&class_ctor_jvm_tys(ir, class), Ty::Unit);
                (class.fq_name(), Some(("<init>".to_string(), descriptor)))
            })
        }
    }
}

fn function_enclosure(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    function: krusty::ir::FunId,
    facade: &str,
) -> Option<(String, Option<(String, String)>)> {
    let declaration = &ir.functions[function as usize];
    // A suspend member whose body moved to its static `$suspendImpl` keeps the member's class.
    // A value class's static `constructor-impl` has no receiver; its owner is the class that
    // declares the member.
    let owner = declaration
        .dispatch_receiver
        .or_else(|| {
            ir.jvm_suspend_impl_bodies
                .get(&function)
                .map(|&(owner, _)| owner)
        })
        .or_else(|| {
            ir.classes
                .iter()
                .find(|class| class.methods.contains(&function))
                .map(|class| class.fq_name)
        })
        .map(TypeName::render)
        // Another file's inline function is a method of that file's facade.
        .or_else(|| {
            ir.foreign_template_facade(function)
                .map(|owner| krusty::jvm::names::classfile_internal_name_of(owner).to_owned())
        })
        .unwrap_or_else(|| facade.to_string());
    let descriptor = function_descriptor(ir, override_results, function);
    Some((owner, Some((declaration.name.clone(), descriptor))))
}

#[cfg(test)]
mod tests {
    use super::class_enclosure;
    use crate::override_results::OverrideResults;
    use krusty::ir::{
        CtorDelegateTarget, FnParamInfo, IrClass, IrCtorArg, IrEnclosure, IrExpr, IrFile,
        IrFunction, IrGeneratedDeclarationDebug, IrSecondaryCtor,
    };
    use krusty::types::{type_name, Visibility};

    use super::Ty;

    fn new_expr(ir: &mut IrFile, internal: krusty::types::TypeName) -> u32 {
        ir.add_expr(IrExpr::New {
            internal,
            args: Vec::new(),
            ctor_params: None,
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        })
    }

    fn ctor_arg(ty: Ty) -> IrCtorArg {
        IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty,
            declared_ty: None,
            is_field: false,
            field_index: None,
            has_default: true,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: krusty::ir::IrCtorParameterProvenance::Value,
            capture_identity: None,
        }
    }

    #[test]
    fn function_default_and_body_classes_use_distinct_enclosing_methods() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/Owner");
        let default_class_name = type_name("sample/Owner$f$default$1");
        let body_class_name = type_name("sample/Owner$f$1");

        let owner = IrClass::synthetic(owner_name);
        let owner_id = ir.add_class(owner);
        let fid = ir.add_fun(IrFunction {
            name: "f".to_string(),
            params: vec![Ty::obj("java/lang/Object")],
            ret: Ty::Unit,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner_name),
            param_checks: Vec::new(),
        });
        ir.classes[owner_id as usize].methods.push(fid);

        let default_new = new_expr(&mut ir, default_class_name);
        ir.facts_mut(fid).params = Some(FnParamInfo::source_defaults(
            vec!["x".to_string()],
            vec![Some(default_new)],
        ));

        let mut default_class = IrClass::synthetic(default_class_name);
        default_class.enclosure = Some(IrEnclosure::Function(fid));
        let default_class_id = ir.add_class(default_class);

        let mut body_class = IrClass::synthetic(body_class_name);
        body_class.enclosure = Some(IrEnclosure::Function(fid));
        let body_class_id = ir.add_class(body_class);

        let overrides = OverrideResults::default();
        assert_eq!(
            class_enclosure(
                &ir,
                &overrides,
                &ir.classes[default_class_id as usize],
                "sample/TestKt"
            ),
            Some((
                "sample/Owner".to_string(),
                Some((
                    "f$default".to_string(),
                    "(Lsample/Owner;Ljava/lang/Object;ILjava/lang/Object;)V".to_string(),
                )),
            ))
        );
        assert_eq!(
            class_enclosure(
                &ir,
                &overrides,
                &ir.classes[body_class_id as usize],
                "sample/TestKt"
            ),
            Some((
                "sample/Owner".to_string(),
                Some(("f".to_string(), "(Ljava/lang/Object;)V".to_string())),
            ))
        );
    }

    #[test]
    fn primary_constructor_default_and_body_classes_use_distinct_enclosing_methods() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/CtorOwner");
        let default_class_name = type_name("sample/CtorOwner$1");
        let body_class_name = type_name("sample/CtorOwner$2");

        let mut owner = IrClass::synthetic(owner_name);
        let default_new = new_expr(&mut ir, default_class_name);
        owner.has_primary_ctor = true;
        owner.ctor_args = vec![ctor_arg(Ty::obj("java/lang/Object"))];
        owner.ctor_param_count = 1;
        let owner_id = ir.add_class(owner);
        ir.insert_class_ctor_defaults_name(owner_name, vec![Some(default_new)]);

        let mut default_class = IrClass::synthetic(default_class_name);
        default_class.enclosure = Some(IrEnclosure::Constructor {
            class: owner_id,
            ordinal: 0,
        });
        let default_class_id = ir.add_class(default_class);

        let mut body_class = IrClass::synthetic(body_class_name);
        body_class.enclosure = Some(IrEnclosure::Constructor {
            class: owner_id,
            ordinal: 0,
        });
        let body_class_id = ir.add_class(body_class);

        let overrides = OverrideResults::default();
        assert_eq!(
            class_enclosure(
                &ir,
                &overrides,
                &ir.classes[default_class_id as usize],
                "sample/TestKt"
            ),
            Some((
                "sample/CtorOwner".to_string(),
                Some((
                    "<init>".to_string(),
                    "(Ljava/lang/Object;ILkotlin/jvm/internal/DefaultConstructorMarker;)V"
                        .to_string(),
                )),
            ))
        );
        assert_eq!(
            class_enclosure(
                &ir,
                &overrides,
                &ir.classes[body_class_id as usize],
                "sample/TestKt"
            ),
            Some((
                "sample/CtorOwner".to_string(),
                Some(("<init>".to_string(), "(Ljava/lang/Object;)V".to_string())),
            ))
        );
    }

    #[test]
    fn secondary_constructor_default_and_body_classes_use_distinct_enclosing_methods() {
        let mut ir = IrFile::default();
        let owner_name = type_name("sample/SecOwner");
        let default_class_name = type_name("sample/SecOwner$1");
        let body_class_name = type_name("sample/SecOwner$2");

        let default_new = new_expr(&mut ir, default_class_name);
        let secondary = IrSecondaryCtor {
            annotations: Default::default(),
            parameter_annotations: Vec::new(),
            source_order: 0,
            lines: Default::default(),
            prefix_params: Vec::new(),
            params: vec![Ty::obj("java/lang/Object")],
            declared_spellings: Default::default(),
            named_params: vec![("x".to_string(), Ty::obj("java/lang/Object"))],
            metadata_visibility: Some(Visibility::Public),
            return_value_status: Default::default(),
            generated_debug: IrGeneratedDeclarationDebug::None,
            vararg_index: None,
            defaults: vec![Some(default_new)],
            delegate_prelude: Vec::new(),
            delegate_args: Vec::new(),
            default_parameters: Vec::new(),
            body: None,
            delegate: CtorDelegateTarget::This {
                target_params: Vec::new(),
                target: krusty::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                default_masks: Vec::new(),
            },
            synthetic: false,
            platform_visible: false,
            vc_params: false,
            param_checks: Vec::new(),
        };
        let mut owner = IrClass::synthetic(owner_name);
        owner.secondary_ctors.push(secondary);
        let owner_id = ir.add_class(owner);

        let mut default_class = IrClass::synthetic(default_class_name);
        default_class.enclosure = Some(IrEnclosure::Constructor {
            class: owner_id,
            ordinal: 1,
        });
        let default_class_id = ir.add_class(default_class);

        let mut body_class = IrClass::synthetic(body_class_name);
        body_class.enclosure = Some(IrEnclosure::Constructor {
            class: owner_id,
            ordinal: 1,
        });
        let body_class_id = ir.add_class(body_class);

        let overrides = OverrideResults::default();
        assert_eq!(
            class_enclosure(
                &ir,
                &overrides,
                &ir.classes[default_class_id as usize],
                "sample/TestKt"
            ),
            Some((
                "sample/SecOwner".to_string(),
                Some((
                    "<init>".to_string(),
                    "(Ljava/lang/Object;ILkotlin/jvm/internal/DefaultConstructorMarker;)V"
                        .to_string(),
                )),
            ))
        );
        assert_eq!(
            class_enclosure(
                &ir,
                &overrides,
                &ir.classes[body_class_id as usize],
                "sample/TestKt"
            ),
            Some((
                "sample/SecOwner".to_string(),
                Some(("<init>".to_string(), "(Ljava/lang/Object;)V".to_string())),
            ))
        );
    }
}
