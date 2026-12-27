//! JVM realization of semantic annotation constructor calls.
//!
//! Common IR keeps an ordinary `New` plus a sparse checked declaration shape. A JVM annotation is an
//! interface and cannot itself be allocated, so this pass creates kotlinc's one implementation class
//! per annotation per source file and retargets every tagged construction to that physical class.

use krusty::fx_hash::{HashMap, HashSet};

use krusty::ir::{
    emitted_declaration_roots, EmittedDeclaration, ExprId, IrClass, IrCtorArg, IrEnclosure, IrExpr,
    IrField, IrFile,
};
use krusty::plugins::serialization::SerialInfoAnnotationClasses;
use krusty::types::{type_name, ClassifierDeclarationName, Ty, TypeName};

/// The declared interface carried by an already-realized annotation implementation.
pub(super) fn implementation_interface(ir: &IrFile, implementation: TypeName) -> Option<TypeName> {
    let class = ir.class_id_by_name(implementation)?;
    ir.classes[class as usize].annotation_impl_of
}

/// A freshly allocated annotation still has its generated implementation as its stack type.
/// Reads from declared variables and results of other expressions retain their own slot types.
pub(super) fn construction_interface(ir: &IrFile, expression: ExprId) -> Option<TypeName> {
    if let Some(construction) = ir.annotation_constructions.get(&expression) {
        return Some(construction.interface);
    }
    let IrExpr::New { internal, .. } = ir.expr(expression) else {
        return None;
    };
    implementation_interface(ir, *internal)
}

/// Give each serial-info annotation class the serialization plugin recorded its nested `Impl`.
pub(crate) fn add_serial_info_implementations(ir: &mut IrFile, facade: &str) {
    let Some(SerialInfoAnnotationClasses(declared)) =
        ir.plugin_facts.take::<SerialInfoAnnotationClasses>()
    else {
        return;
    };
    for interface in declared {
        let class = ir
            .class_id_by_name(interface)
            .expect("a recorded annotation class is declared in this file");
        let members = ir.classes[class as usize]
            .fields
            .iter()
            .map(|field| (field.name.clone(), field.ty))
            .collect::<Vec<_>>();
        let name = interface.nested_child("Impl");
        let mut implementation =
            annotation_implementation(name, interface, &members, IrEnclosure::Classifier(class));
        implementation.annotation_impl_is_member = true;
        implementation.declaration_name = Some(ClassifierDeclarationName::Nested {
            owner: interface,
            name: "Impl".into(),
        });
        implementation.enclosure = None;
        crate::local_class_names::record_generated_child_path(
            ir,
            name,
            Some(interface),
            facade,
            "Impl",
        );
        if let Some(defaults) = ir.class_ctor_defaults_name(interface).cloned() {
            ir.insert_class_ctor_defaults_name(name, defaults);
        }
        ir.add_class(implementation);
        evaluate_defaults_in(ir, interface, name);
    }
}

/// The `Impl` of `interface` evaluates its declaration defaults, so the annotation constructions
/// among them, and those their own defaults make, are evaluated in `scope`.
fn evaluate_defaults_in(ir: &mut IrFile, interface: TypeName, scope: TypeName) {
    let mut pending = ir
        .class_ctor_defaults_name(interface)
        .into_iter()
        .flatten()
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    let mut seen = HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let Some(construction) = ir.annotation_constructions.get_mut(&expression) {
            if !construction.scopes.contains(&Some(scope)) {
                construction.scopes.push(Some(scope));
            }
            pending.extend(construction.defaults.iter().flatten().copied());
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
}

/// Where `owner` falls in kotlinc's class emission order: classes in declaration order, each after
/// its nested classes. A source class precedes the siblings a plugin adds, and the file facade
/// (`None`) follows every class.
fn emission_rank(
    ir: &IrFile,
    class_order: &HashMap<TypeName, usize>,
    owner: Option<TypeName>,
) -> Vec<(u8, usize)> {
    const SOURCE: u8 = 0;
    const GENERATED: u8 = 1;
    // Sorts a class after every class nested in it.
    const END: (u8, usize) = (2, 0);
    let Some(mut name) = owner else {
        return vec![END, END];
    };
    // A serial-info `Impl` is a member of its annotation class, so it is lowered where that class
    // is declared, not where this pass appended it.
    if let Some(&index) = class_order.get(&name) {
        let class = &ir.classes[index];
        if class.annotation_impl_is_member {
            name = class.annotation_impl_of.unwrap_or(name);
        }
    }
    let mut path = std::iter::successors(Some(name), |name| name.nested_owner())
        .filter_map(|name| class_order.get(&name).copied())
        .map(|index| {
            let class = u32::try_from(index).expect("too many classes for a class id");
            // A generated companion carries its owner's order; it is added, like any other.
            match ir.class_source_order(class) {
                Some(order) if !ir.classes[index].is_compiler_generated => (SOURCE, order as usize),
                _ => (GENERATED, index),
            }
        })
        .collect::<Vec<_>>();
    path.reverse();
    path.push(END);
    path
}

pub(crate) fn lower_annotation_constructions(ir: &mut IrFile, facade: &str) {
    let sites = std::mem::take(&mut ir.annotation_constructions);
    if sites.is_empty() {
        return;
    }

    // The implementation belongs to the first classifier kotlinc emits that constructs it, and to
    // the file facade only when no classifier does.
    let class_order = ir
        .classes
        .iter()
        .enumerate()
        .map(|(index, class)| (class.fq_name_id(), index))
        .collect::<HashMap<_, _>>();
    let mut lexical_owners = HashMap::<TypeName, Option<TypeName>>::default();
    for site in sites.values() {
        for &scope in &site.scopes {
            let candidate = emission_rank(ir, &class_order, scope);
            let earlier = lexical_owners
                .get(&site.interface)
                .is_none_or(|&current| candidate < emission_rank(ir, &class_order, current));
            if earlier {
                lexical_owners.insert(site.interface, scope);
            }
        }
    }

    let public_abi = public_abi_interfaces(ir, &sites);
    let mut implementations = HashMap::<TypeName, TypeName>::default();
    let mut generated = Vec::new();
    for expression in 0..ir.exprs.len() as u32 {
        // A construction evaluated nowhere in this source (inside an annotation declaration's
        // default no construction here uses) is no allocation: kotlinc generates nothing for it.
        let Some(site) = sites
            .get(&expression)
            .filter(|site| !site.scopes.is_empty())
        else {
            continue;
        };
        let implementation = *implementations.entry(site.interface).or_insert_with(|| {
            let owner = lexical_owners.get(&site.interface).copied().flatten();
            let lexical_owner = owner
                .map(TypeName::render)
                .unwrap_or_else(|| facade.to_string());
            // kotlinc encloses the implementation in its owner as a whole, with no method.
            let enclosure = owner.map_or(IrEnclosure::File, |owner| {
                let class = class_order[&owner];
                IrEnclosure::Classifier(
                    u32::try_from(class).expect("too many classes for a class id"),
                )
            });
            let interface_fragment = site.interface.render().replace(['/', '$'], "_");
            let segment = format!("annotationImpl${interface_fragment}$0");
            let implementation = type_name(&format!("{lexical_owner}${segment}"));
            // kotlinc declares the implementation as a child of its owner, which its
            // `InnerClasses` order reads.
            crate::local_class_names::record_generated_child_path(
                ir,
                implementation,
                owner,
                facade,
                &segment,
            );
            if public_abi.contains(&site.interface) {
                ir.public_abi_annotation_implementations
                    .insert(implementation);
            }
            generated.push(annotation_implementation(
                implementation,
                site.interface,
                &site.members,
                enclosure,
            ));
            implementation
        });
        // The implementation's default stub evaluates the declaration defaults. A construction
        // that supplies every element (a nested default value) carries none, so the first site
        // that does supplies them.
        if site.defaults.iter().any(Option::is_some)
            && ir.class_ctor_defaults_name(implementation).is_none()
        {
            ir.insert_class_ctor_defaults_name(implementation, site.defaults.clone());
        }

        let IrExpr::New {
            internal,
            external_target,
            ..
        } = &mut ir.exprs[expression as usize]
        else {
            panic!("annotation-construction fact must point at IrExpr::New");
        };
        assert_eq!(
            *internal, site.interface,
            "annotation-construction identity must match its New target"
        );
        *internal = implementation;
        // The checked dependency constructor identified the annotation declaration, not a JVM
        // allocation target. This pass has replaced it with a generated in-file implementation;
        // leaving the provider identity attached would make external-call realization attempt to
        // invoke the annotation interface's nonexistent constructor/default stub.
        *external_target = None;
    }
    for class in generated {
        ir.add_class(class);
    }
}

/// The annotations whose implementation joins the public ABI. kotlinc decides when it creates the
/// implementation, at the first construction it lowers in declaration order: when that one is
/// evaluated in the scope of an `inline` function other code can inline (one that is not private,
/// nor a member of a private class), its lambdas and local classes included, the class is
/// `isInPublicInlineScope`.
///
/// The constructions are those of the emitted declaration roots ([`emitted_declaration_roots`]),
/// the inventory every target's emission walks, each ordered by the frontend's source order of the
/// declaration it is evaluated in: a function (a lambda or a local class's member by the
/// declaration it is written in), a property's initializer, an `init` block, or a constructor with
/// its delegation. Arena positions say nothing about it. The JVM's default-argument wrappers
/// ([`crate::default_wrappers::evaluated_defaults`]) add the defaults they evaluate, each
/// ordered by the function or constructor it belongs to; a default no wrapper fills is no code.
fn public_abi_interfaces(
    ir: &IrFile,
    sites: &HashMap<u32, krusty::ir::IrAnnotationConstruction>,
) -> HashSet<TypeName> {
    // A class's initialization runs its property initializers and `init` blocks; each is its own
    // declaration.
    let initializers: HashMap<ExprId, u32> = ir
        .checked_properties
        .values()
        .filter_map(|property| Some((property.initializer?, property.source_order)))
        .chain(
            ir.checked_class_initializers
                .iter()
                .map(|initializer| (initializer.body, initializer.source_order)),
        )
        .collect();
    let mut roots = emitted_declaration_roots(ir)
        .into_iter()
        .map(|root| (root.declaration, root.root))
        .chain(crate::default_wrappers::evaluated_defaults(ir))
        .map(|(declaration, root)| (Scope::of_declaration(ir, declaration), root))
        .collect::<Vec<_>>();
    roots.sort_by_key(|(scope, _)| scope.order);
    let mut first_sites = FirstSites::default();
    for (scope, root) in roots {
        first_sites.visit(ir, sites, root, scope, &initializers);
    }
    first_sites
        .0
        .into_iter()
        .filter(|(_, first)| first.public)
        .map(|(interface, _)| interface)
        .collect()
}

/// Where a construction is evaluated: the source order of its declaration, and whether that is
/// in a public inline function's scope.
#[derive(Clone, Copy)]
struct Scope {
    order: u32,
    public: bool,
}

impl Scope {
    /// The scope of the code `declaration` emits. Code written in a function is ordered by the
    /// outermost function it is in; a property's or a class's own code by that declaration.
    fn of_declaration(ir: &IrFile, declaration: EmittedDeclaration) -> Self {
        match declaration {
            EmittedDeclaration::Function(function) => {
                let (root, public) = enclosing(ir, Some(IrEnclosure::Function(function)));
                Self::ordered(
                    ir.facts(root.unwrap_or(function)).source_order.as_ref(),
                    public,
                )
            }
            EmittedDeclaration::Static(index) => Self {
                order: ir.statics[index].source_order,
                public: false,
            },
            EmittedDeclaration::PrimaryConstructor(class) => {
                Self::of_class_code(ir, class, ir.class_source_order(class))
            }
            EmittedDeclaration::SecondaryConstructor { class, ordinal } => Self::of_class_code(
                ir,
                class,
                Some(ir.classes[class as usize].secondary_ctors[ordinal].source_order),
            ),
            EmittedDeclaration::LocalDelegateAccessor { plan, setter } => {
                let plan = &ir.local_delegate_plans[plan];
                let accessor = if setter {
                    plan.setter
                        .as_ref()
                        .expect("local delegate setter accessor")
                } else {
                    &plan.getter
                };
                Self {
                    order: accessor.source_order,
                    public: plan
                        .inline_declaration
                        .is_some_and(|inline| !inline.visibility.is_private()),
                }
            }
        }
    }

    /// The scope of a constructor of `class` at `own` source order: a local class's is the
    /// function it is written in.
    fn of_class_code(ir: &IrFile, class: krusty::ir::ClassId, own: Option<u32>) -> Self {
        let (root, public) = enclosing(ir, ir.classes[class as usize].enclosure);
        match root {
            Some(root) => Self::ordered(ir.facts(root).source_order.as_ref(), public),
            None => Self::ordered(own.as_ref(), public),
        }
    }

    /// A scope at `order`, last when the declaration has none.
    fn ordered(order: Option<&u32>, public: bool) -> Self {
        Self {
            order: order.copied().unwrap_or(u32::MAX),
            public,
        }
    }
}

/// The outermost function `enclosure` is in, and whether it is in a public inline function's
/// scope.
fn enclosing(ir: &IrFile, enclosure: Option<IrEnclosure>) -> (Option<u32>, bool) {
    let functions =
        crate::ir_emit::enclosure::enclosing_functions(ir, enclosure).collect::<Vec<_>>();
    let public = functions.iter().any(|&(enclosing, owner)| {
        ir.inline_fns.contains(&enclosing)
            && !ir.method_visibility(enclosing).is_private()
            && owner.is_none_or(|owner| {
                !ir.class_visibilities
                    .get(&owner)
                    .is_some_and(|visibility| visibility.is_private())
            })
    });
    (functions.last().map(|&(root, _)| root), public)
}

/// Each annotation's first construction in declaration order.
#[derive(Default)]
struct FirstSites(HashMap<TypeName, Scope>);

impl FirstSites {
    /// Record the constructions under `root`, in `scope` unless they lie in one of `declarations`
    /// (an initializer's own root, with its order).
    fn visit(
        &mut self,
        ir: &IrFile,
        sites: &HashMap<u32, krusty::ir::IrAnnotationConstruction>,
        root: ExprId,
        scope: Scope,
        declarations: &HashMap<ExprId, u32>,
    ) {
        let mut pending = vec![(root, scope)];
        while let Some((expression, mut scope)) = pending.pop() {
            if let Some(&order) = declarations.get(&expression) {
                scope.order = order;
            }
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                pending.push((child, scope));
            });
            let Some(site) = sites
                .get(&expression)
                .filter(|site| !site.scopes.is_empty())
            else {
                continue;
            };
            self.0
                .entry(site.interface)
                .and_modify(|first| {
                    if scope.order < first.order {
                        *first = scope;
                    }
                })
                .or_insert(scope);
        }
    }
}

fn annotation_implementation(
    fq_name: TypeName,
    interface: TypeName,
    members: &[(String, Ty)],
    enclosure: IrEnclosure,
) -> IrClass {
    IrClass {
        declaration_context: None,
        declaration_name: None,
        fq_name,
        is_source_declared: false,
        is_compiler_generated: false,
        ownership: krusty::ir::ClassOwnership::ThisUnit,
        is_anonymous_object: false,
        site_name: None,
        enclosure: Some(enclosure),
        is_inner_class: false,
        is_local_class: false,
        is_value: false,
        is_full_value: false,
        is_data: false,
        is_script: false,
        decl_line: 0,
        decl_start_line: 0,
        decl_end_line: 0,
        primary_ctor_lines: krusty::ir::IrPrimaryCtorLines::default(),
        type_param_bounds: Vec::new(),
        type_params: Vec::new(),
        captured_type_params: Vec::new(),
        supertypes: Vec::new(),
        interfaces_before_superclass: 0,
        properties: Vec::new(),
        fields: members
            .iter()
            .map(|(name, ty)| IrField::new(name.clone(), *ty))
            .collect(),
        field_annotations: Vec::new(),
        primary_ctor_annotations: krusty::ir::DeclarationAnnotations::default(),
        property_annotations: Vec::new(),
        ctor_param_count: members.len() as u32,
        constructor_prefix_count: 0,
        ctor_args: members
            .iter()
            .map(|(name, ty)| IrCtorArg {
                name: Some(name.clone()),
                context_kind: krusty::types::ContextParameterKind::None,
                ty: *ty,
                declared_ty: None,
                is_field: true,
                field_index: None,
                has_default: false,
                is_vararg: false,
                type_param: None,
                check: None,
                anonymous_super_forward: None,
                capture: None,
                provenance: krusty::ir::IrCtorParameterProvenance::Value,
                capture_identity: None,
            })
            .collect(),
        ctor_param_annotations: Vec::new(),
        init_body: None,
        pre_super_param_fields: Vec::new(),
        explicit_param_stores: false,
        methods: Vec::new(),
        installed_interface_overrides: Vec::new(),
        is_interface: false,
        is_fun_interface: false,
        is_annotation: false,
        annotation_impl_of: Some(interface),
        annotation_impl_is_member: false,
        is_sealed: false,
        sealed_subclasses: Default::default(),
        is_abstract: false,
        has_unimplemented_abstract_members: false,
        is_open: false,
        superclass: type_name("kotlin/Any"),
        super_arg_prelude: Vec::new(),
        super_args: Vec::new(),
        super_ctor_params: Vec::new(),
        super_ctor: krusty::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
        is_enum: false,
        enum_entries: Vec::new(),
        is_enum_entry: false,
        prop_ref: None,
        func_ref: None,
        lambda: None,
        sam_wrapper: None,
        bridges: Vec::new(),
        interfaces: vec![interface].into(),
        is_object: false,
        is_companion: false,
        companion_class: None,
        activation: Default::default(),
        published_nested_classifiers: Vec::new(),
        secondary_ctors: Vec::new(),
        has_primary_ctor: true,
        applied_annotations: krusty::ir::DeclarationAnnotations::default(),
        annotation_retention: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::ExternalCallableId;

    #[test]
    fn external_annotation_construction_becomes_an_internal_implementation_allocation() {
        let interface = type_name("dependency/Marker");
        let mut ir = IrFile::default();
        let value = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::String("OK".into())));
        let construction = ir.add_expr(IrExpr::New {
            internal: interface,
            args: vec![value],
            ctor_params: Some(vec![Ty::String]),
            declared_params: None,
            ctor_desc: None,
            external_target: Some(ExternalCallableId::from_raw(7)),
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        ir.annotation_constructions.insert(
            construction,
            krusty::ir::IrAnnotationConstruction {
                arguments: krusty::libraries::AnnotationArgumentProvenance::from_selected(
                    1,
                    &[0],
                    &[],
                )
                .unwrap(),
                interface,
                members: vec![("value".into(), Ty::String)],
                defaults: vec![None],
                scopes: vec![None],
                external: true,
            },
        );

        lower_annotation_constructions(&mut ir, "sample/MainKt");

        let IrExpr::New {
            internal,
            external_target,
            ..
        } = ir.expr(construction)
        else {
            panic!("annotation construction remains an allocation")
        };
        assert!(internal
            .render()
            .contains("$annotationImpl$dependency_Marker$0"));
        assert_eq!(*external_target, None);
        assert!(ir.classes.iter().any(|class| {
            class.fq_name_id() == *internal && class.annotation_impl_of == Some(interface)
        }));
        assert_eq!(construction_interface(&ir, construction), Some(interface));
        let parameter = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(parameter, Ty::obj_name(interface));
        assert_eq!(construction_interface(&ir, parameter), None);
    }
}
