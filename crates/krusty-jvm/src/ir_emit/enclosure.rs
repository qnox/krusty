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
    scope_enclosure(ir, override_results, c.enclosure?, facade)
}

/// Record `owner` and its `method` (`(name, descriptor)`, when a method immediately encloses the
/// class) as a class's `EnclosingMethod`.
pub(super) fn write_enclosure(
    writer: &mut krusty::jvm::classfile::ClassWriter,
    owner: &str,
    method: Option<&(String, String)>,
) {
    writer.set_enclosure(
        owner,
        method.map(|(name, descriptor)| (name.as_str(), descriptor.as_str())),
    );
}

/// A class's realized enclosure: its owner class and, when a method immediately encloses it, that
/// method's `(name, descriptor)`.
pub(super) type RealizedEnclosure = (String, Option<(String, String)>);

/// Give a generated class its `EnclosingMethod` and its `InnerClasses` rows together: both derive
/// from the one scope the class is declared in.
pub(super) fn enclose_class(
    ir: &IrFile,
    env: &super::EmitEnv,
    class: &krusty::ir::IrClass,
    facade: &str,
    writer: &mut krusty::jvm::classfile::ClassWriter,
) {
    let enclosure = class_enclosure(ir, env.override_results, class, facade);
    enclose_class_in(env, enclosure, writer);
}

/// [`enclose_class`] for a producer that has already settled the class's enclosure.
pub(super) fn enclose_class_in(
    env: &super::EmitEnv,
    enclosure: Option<RealizedEnclosure>,
    writer: &mut krusty::jvm::classfile::ClassWriter,
) {
    if let Some((owner, method)) = enclosure {
        write_enclosure(writer, &owner, method.as_ref());
    }
    env.inner_classes.register(writer);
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
    writer.set_enclosure(
        &metadata.enclosing_class,
        Some((&metadata.enclosing_method, &metadata.enclosing_descriptor)),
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
    enclosure: Option<krusty::ir::IrEnclosure>,
) -> impl Iterator<Item = (krusty::ir::FunId, Option<TypeName>)> + '_ {
    enclosing_functions_in(ir, enclosure, false)
}

/// [`enclosing_functions`] that also continues from a lambda's implementation function, which no
/// class owns, to the scope its literal is written in. What a declaration inside a lambda inherits
/// from the inline function the lambda is written in asks for this walk.
pub(crate) fn enclosing_functions_through_lambdas(
    ir: &IrFile,
    enclosure: Option<krusty::ir::IrEnclosure>,
) -> impl Iterator<Item = (krusty::ir::FunId, Option<TypeName>)> + '_ {
    enclosing_functions_in(ir, enclosure, true)
}

fn enclosing_functions_in(
    ir: &IrFile,
    mut enclosure: Option<krusty::ir::IrEnclosure>,
    through_lambdas: bool,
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
        // A lambda's implementation function that no class owns is code of the scope the lambda
        // is written in.
        if owner.is_none() && through_lambdas {
            if let Some(&written_in) = ir.lambda_enclosures.get(&function) {
                enclosure = Some(written_in);
                continue;
            }
        }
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
            let mut parameters = if ordinal == 0 {
                class_ctor_jvm_tys(ir, declaration)
            } else {
                let constructor = declaration
                    .secondary_ctors
                    .get(ordinal.saturating_sub(1) as usize)
                    .unwrap_or_else(|| panic!("constructor enclosure has no declared constructor"));
                let mut parameters = secondary_prefix_jvm_tys(ir, declaration, constructor);
                parameters.extend(jvm_tys(&constructor.params));
                parameters
            };
            if declaration.is_enum {
                parameters.splice(0..0, [Ty::String, Ty::Int]);
            }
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
