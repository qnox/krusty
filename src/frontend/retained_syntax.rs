//! Bounded parser syntax retained for Pass-1-only executable work.
//!
//! Production signature extraction runs while one source is active. Afterwards only inline bodies
//! and compile-time constant initializers may still need parser syntax. This compactor follows those
//! roots, rewrites every retained parser identity densely, and drops neighboring ordinary bodies.

use crate::fx_hash::{HashMap, HashSet};

use crate::ast::{
    ClassDecl, ClassInit, CtorDelegation, Decl, Expr, ExprId, File, FunBody, FunDecl, Param,
    PropDecl, Stmt, StmtId, TemplatePart, UseSiteAnnotation, WhenCondition,
};

const MISSING_EXPR: ExprId = ExprId(u32::MAX);

/// Whether compaction replaced `expression` after dropping its owning ordinary body.
pub(super) fn is_missing_expr(expression: ExprId) -> bool {
    expression == MISSING_EXPR
}

#[derive(Default)]
struct Reachable {
    expressions: HashSet<ExprId>,
    /// Initializer block roots kept only as empty blocks so `file.expr_span(block)` stays valid
    /// after compaction drops their body statements and inner expressions.
    span_only_expressions: HashSet<ExprId>,
    statements: HashSet<StmtId>,
}

impl Reachable {
    fn expression(&mut self, file: &File, root: ExprId) {
        if !self.expressions.insert(root) {
            return;
        }
        let mut expressions = Vec::new();
        let mut statements = Vec::new();
        file.any_child_expr(
            root,
            &mut |child| {
                expressions.push(child);
                false
            },
            &mut |child| {
                statements.push(child);
                false
            },
        );
        for child in expressions {
            self.expression(file, child);
        }
        for child in statements {
            self.statement(file, child);
        }
        if let Some(&declaration) = file.anonymous_object_classes.get(&root) {
            self.declaration(file, declaration);
        }
        self.use_site_annotation_arguments(file, file.expression_annotations.get(&root));
    }

    /// The arguments of the annotations on a retained statement or expression: checking it opens
    /// their policies and checks those applications.
    fn use_site_annotation_arguments(
        &mut self,
        file: &File,
        annotations: Option<&Vec<UseSiteAnnotation>>,
    ) {
        for annotation in annotations.into_iter().flatten() {
            for &argument in &annotation.arguments {
                self.expression(file, argument);
            }
        }
    }

    fn statement(&mut self, file: &File, statement: StmtId) {
        if !self.statements.insert(statement) {
            return;
        }
        let mut expressions = Vec::new();
        file.any_child_stmt(statement, &mut |child| {
            expressions.push(child);
            false
        });
        for child in expressions {
            self.expression(file, child);
        }
        if let Some(&call) = file.assignment_overload_calls.get(&statement.0) {
            self.expression(file, call);
        }
        self.use_site_annotation_arguments(file, file.statement_annotations.get(&statement));
        match file.stmt(statement) {
            Stmt::LocalFun(function) => self.function(file, function),
            Stmt::LocalTypeAlias(alias) => self.roots(
                file,
                type_alias_annotation_arguments(std::slice::from_ref(alias)),
            ),
            Stmt::LocalClass(_) => {
                if let Some(&declaration) = file.local_class_decls.get(&statement) {
                    self.declaration(file, declaration);
                    if let Some(nested) = file.local_class_nested.get(&statement) {
                        for &declaration in nested {
                            self.declaration(file, declaration);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn roots(&mut self, file: &File, roots: impl IntoIterator<Item = ExprId>) {
        for root in roots {
            self.expression(file, root);
        }
    }

    fn function(&mut self, file: &File, function: &FunDecl) {
        let mut roots = Vec::new();
        file.any_fun_expr(function, &mut |root| {
            roots.push(root);
            false
        });
        self.roots(file, roots);
    }

    fn property(&mut self, file: &File, property: &PropDecl) {
        self.roots(
            file,
            property
                .annotation_args
                .iter()
                .flatten()
                .copied()
                .chain(
                    property
                        .context_params
                        .iter()
                        .flat_map(parameter_expression_roots),
                )
                .chain(property.init)
                .chain(property.delegate)
                .chain(property.getter.as_ref().and_then(fun_body_root))
                .chain(
                    property
                        .setter
                        .as_ref()
                        .and_then(|setter| setter.body.as_ref())
                        .and_then(fun_body_root),
                ),
        );
    }

    fn declaration(&mut self, file: &File, declaration: crate::ast::DeclId) {
        let mut roots = Vec::new();
        file.any_decl_expr(declaration, &mut |root| {
            roots.push(root);
            false
        });
        self.roots(file, roots);
        let Decl::Class(class) = file.decl(declaration) else {
            return;
        };
        // Parser-hoisted nested declarations are not children of `ClassDecl`; source containment is
        // the structural ownership relation already used by compact header inventory.
        let nested = file
            .decls
            .iter()
            .copied()
            .filter(|candidate| *candidate != declaration)
            .filter(|candidate| match file.decl(*candidate) {
                Decl::Class(candidate) => {
                    class.span.lo <= candidate.span.lo && candidate.span.hi <= class.span.hi
                }
                Decl::Fun(_) | Decl::Property(_) => false,
            })
            .collect::<Vec<_>>();
        for nested in nested {
            self.declaration(file, nested);
        }
    }
}

fn parameter_expression_roots(parameter: &Param) -> impl Iterator<Item = ExprId> + '_ {
    parameter
        .annotation_args
        .iter()
        .flatten()
        .copied()
        .chain(parameter.default)
}

fn fun_body_root(body: &FunBody) -> Option<ExprId> {
    match body {
        FunBody::Expr(root) | FunBody::Block(root) => Some(*root),
        FunBody::None => None,
    }
}

/// Whether the class declares a signature-owned default anywhere the SignatureDefaults pass
/// checks: primary-constructor property parameters, member methods, secondary constructors, and
/// enum-entry methods.
fn class_owns_signature_default(class: &ClassDecl) -> bool {
    class
        .props
        .iter()
        .any(|parameter| parameter.default.is_some())
        || class
            .methods
            .iter()
            .flat_map(|method| &method.params)
            .any(|parameter| parameter.default.is_some())
        || class
            .secondary_ctors
            .iter()
            .flat_map(|constructor| &constructor.params)
            .any(|parameter| parameter.default.is_some())
        || class
            .enum_entries
            .iter()
            .flat_map(|entry| &entry.methods)
            .flat_map(|method| &method.params)
            .any(|parameter| parameter.default.is_some())
}

/// Whether `class` declares any `inline` member whose checked FIR Pass 1 must construct.
fn class_owns_inline_body(class: &ClassDecl) -> bool {
    class.methods.iter().any(FunDecl::is_inline)
        || class.body_props.iter().any(|property| {
            property.getter_inline
                || property
                    .setter
                    .as_ref()
                    .is_some_and(|setter| setter.is_inline)
        })
        || class.enum_entries.iter().any(|entry| {
            entry.methods.iter().any(FunDecl::is_inline)
                || entry.props.iter().any(|property| {
                    property.getter_inline
                        || property
                            .setter
                            .as_ref()
                            .is_some_and(|setter| setter.is_inline)
                })
        })
}

fn retain_parameter_defaults<'a>(
    retained: &mut Reachable,
    file: &File,
    parameters: impl IntoIterator<Item = &'a Param>,
) {
    retained.roots(
        file,
        parameters
            .into_iter()
            .filter_map(|parameter| parameter.default),
    );
}

fn retain_pass_one_property(retained: &mut Reachable, file: &File, property: &PropDecl) {
    if property.is_const {
        retained.property(file, property);
        return;
    }
    if property.getter_inline {
        retained.roots(file, property.getter.as_ref().and_then(fun_body_root));
    }
    if property
        .setter
        .as_ref()
        .is_some_and(|setter| setter.is_inline)
    {
        retained.roots(
            file,
            property
                .setter
                .as_ref()
                .and_then(|setter| setter.body.as_ref())
                .and_then(fun_body_root),
        );
    }
}

fn collect_pass_one_roots(file: &File) -> Reachable {
    let mut retained = Reachable::default();
    for declaration in &file.decl_arena {
        // Checked declaration metadata is published after stable signature finalization: the
        // arguments of every declaration's own annotations are folded before any body is checked.
        // The declarations' bodies stay with their ordinary declaration units.
        retained.roots(file, declaration_annotation_arguments(declaration));
        match declaration {
            Decl::Fun(function) => {
                retain_parameter_defaults(&mut retained, file, &function.params);
                if function.is_inline() {
                    retained.function(file, function);
                }
            }
            Decl::Property(property) => retain_pass_one_property(&mut retained, file, property),
            Decl::Class(class) => {
                retained.roots(
                    file,
                    class.props.iter().filter_map(|parameter| parameter.default),
                );
                for method in &class.methods {
                    retain_parameter_defaults(&mut retained, file, &method.params);
                }
                for constructor in &class.secondary_ctors {
                    retain_parameter_defaults(&mut retained, file, &constructor.params);
                }
                for entry in &class.enum_entries {
                    for method in &entry.methods {
                        retain_parameter_defaults(&mut retained, file, &method.params);
                    }
                }
                let has_inline_body = class_owns_inline_body(class);
                if class_owns_signature_default(class) || has_inline_body {
                    // Checking any signature default of this class re-enters it in
                    // SignatureDefaults mode, and checking a selected inline member enters it
                    // through the ordinary class checker. Both header checks evaluate the
                    // `super(…)` arguments and each interface-delegation value unconditionally.
                    // Those expressions must survive compaction; init blocks, property
                    // initializers, and constructor delegation arguments stay per-selection.
                    retained.roots(file, class.base_args.iter().copied());
                    retained.roots(
                        file,
                        class
                            .interface_delegations
                            .iter()
                            .map(|delegation| delegation.value),
                    );
                }
                if has_inline_body {
                    // Checking a selected inline member enters its enclosing class through the
                    // ordinary class checker. That checker folds every class-owned declaration
                    // annotation before it reaches the selected body, so these are bounded header
                    // roots rather than neighboring ordinary bodies.
                    retained.roots(
                        file,
                        class
                            .props
                            .iter()
                            .flat_map(|property| property.annotation_args.iter().flatten().copied())
                            .chain(class.body_props.iter().flat_map(|property| {
                                property.annotation_args.iter().flatten().copied()
                            }))
                            .chain(
                                class.enum_entries.iter().flat_map(|entry| {
                                    entry.annotation_args.iter().flatten().copied()
                                }),
                            )
                            .chain(class.secondary_ctors.iter().flat_map(|constructor| {
                                constructor.annotation_args.iter().flatten().copied()
                            }))
                            .chain(class.primary_ctor_annotation_args.iter().flatten().copied()),
                    );
                }
                for method in &class.methods {
                    if method.is_inline() {
                        retained.function(file, method);
                    }
                }
                for property in &class.body_props {
                    retain_pass_one_property(&mut retained, file, property);
                }
                for entry in &class.enum_entries {
                    for method in &entry.methods {
                        if method.is_inline() {
                            retained.function(file, method);
                        }
                    }
                    for property in &entry.props {
                        retain_pass_one_property(&mut retained, file, property);
                    }
                    for step in &entry.init_order {
                        if let ClassInit::Block(body) = step {
                            retained.span_only_expressions.insert(*body);
                        }
                    }
                }
                for step in &class.init_order {
                    if let ClassInit::Block(body) = step {
                        retained.span_only_expressions.insert(*body);
                    }
                }
            }
        }
    }
    retained.roots(
        file,
        type_alias_annotation_arguments(&file.type_alias_decls),
    );
    // File, declaration-type-parameter, type-use, and initializer annotations are header syntax. Inline
    // checking may still consult their suppression/contract arguments, and stable type-use
    // annotation publication folds the type-use ones, so retain these bounded roots as well.
    retained.roots(
        file,
        file.file_annotations
            .iter()
            .flat_map(|(_, arguments)| arguments.iter().copied())
            .chain(
                file.declaration_type_parameter_annotations
                    .values()
                    .flatten()
                    .flat_map(|parameter| parameter.annotation_args.iter().flatten().copied()),
            )
            .chain(file.type_annotation_arguments.values().flatten().copied())
            .chain(
                file.init_blocks
                    .values()
                    .flat_map(|header| header.annotation_args.iter().flatten().copied()),
            ),
    );
    // A default or inline member declared inside a nested/local/anonymous classifier is checked
    // in the lexical scope where that classifier was introduced. Preserve its enclosing top-level
    // declaration unit until Pass-1 preparation completes: the checker must walk preceding locals,
    // sibling properties, and receiver rungs rather than checking the fragment from an invented file
    // scope. This syntax remains Pass-1-only and is discarded immediately afterward.
    let local_retained_units = file
        .decl_arena
        .iter()
        .enumerate()
        .filter_map(|(index, declaration)| {
            let Decl::Class(class) = declaration else {
                return None;
            };
            let id = crate::ast::DeclId(index as u32);
            let local_classifier = file.is_local_declaration(id)
                || file.local_class_enclosing_declarations.contains_key(&id)
                || file.is_anonymous_object_class(id);
            (class_owns_signature_default(class)
                || (local_classifier && class_owns_inline_body(class)))
            .then_some(class.span)
        })
        .filter_map(|local_span| {
            file.decls
                .iter()
                .copied()
                .filter(|declaration| !file.is_local_declaration(*declaration))
                .filter_map(|declaration| {
                    let span = match file.decl(declaration) {
                        Decl::Fun(function) => function.span,
                        Decl::Class(class) => class.span,
                        Decl::Property(property) => property.span,
                    };
                    (span != local_span && span.lo <= local_span.lo && local_span.hi <= span.hi)
                        .then_some((span.hi - span.lo, declaration))
                })
                // Parser-hoisted anonymous and nested classifiers can themselves appear in
                // `file.decls`. The bounded parser unit is the outermost containing declaration,
                // not the nearest hoisted classifier.
                .max_by_key(|(size, _)| *size)
                .map(|(_, declaration)| declaration)
        })
        .collect::<HashSet<_>>();
    crate::trace_compiler!(
        "fir",
        "Pass 1 retained nested-default/inline units={:?}",
        local_retained_units
    );
    for declaration in local_retained_units {
        retained.declaration(file, declaration);
    }
    crate::trace_compiler!(
        "fir",
        "Pass 1 retained syntax expressions={} statements={}",
        retained.expressions.len(),
        retained.statements.len(),
    );
    retained
}

pub(super) fn has_declaration_annotation_arguments(file: &File) -> bool {
    type_alias_annotation_arguments(&file.type_alias_decls)
        .chain(
            file.decl_arena
                .iter()
                .flat_map(declaration_annotation_arguments),
        )
        .next()
        .is_some()
}

fn type_alias_annotation_arguments(
    aliases: &[crate::ast::TypeAliasDecl],
) -> impl Iterator<Item = ExprId> + '_ {
    aliases
        .iter()
        .flat_map(|alias| alias.annotation_args.iter().flatten().copied())
}

fn function_annotation_arguments(function: &FunDecl) -> impl Iterator<Item = ExprId> + '_ {
    function.annotation_args.iter().flatten().copied().chain(
        function
            .params
            .iter()
            .flat_map(|parameter| parameter.annotation_args.iter().flatten().copied()),
    )
}

/// The arguments of the annotations written on a declaration and on the members a classifier
/// declares itself: its methods, body properties and their accessors, enum entries and their
/// members, and its constructors, with the value parameters of each function and constructor.
/// Checked declaration-annotation publication folds exactly these applications.
fn declaration_annotation_arguments(declaration: &Decl) -> impl Iterator<Item = ExprId> + '_ {
    let (functions, properties, classifier, constructors): (
        &[FunDecl],
        &[PropDecl],
        Option<&ClassDecl>,
        Option<&ClassDecl>,
    ) = match declaration {
        Decl::Fun(function) => (std::slice::from_ref(function), &[], None, None),
        Decl::Property(property) => (&[], std::slice::from_ref(property), None, None),
        Decl::Class(class) => (&class.methods, &class.body_props, Some(class), Some(class)),
    };
    let classifier = classifier.into_iter().flat_map(|class| {
        class
            .annotation_args
            .iter()
            .flatten()
            .copied()
            .chain(type_alias_annotation_arguments(&class.type_aliases))
    });
    let entries = constructors.into_iter().flat_map(|class| {
        class.enum_entries.iter().flat_map(|entry| {
            entry
                .annotation_args
                .iter()
                .flatten()
                .copied()
                .chain(entry.methods.iter().flat_map(function_annotation_arguments))
                .chain(entry.props.iter().flat_map(property_annotation_arguments))
        })
    });
    let functions = functions.iter().flat_map(function_annotation_arguments);
    let properties = properties.iter().flat_map(property_annotation_arguments);
    let constructors = constructors.into_iter().flat_map(|class| {
        class
            .primary_ctor_annotation_args
            .iter()
            .flatten()
            .copied()
            .chain(class.secondary_ctors.iter().flat_map(|constructor| {
                constructor.annotation_args.iter().flatten().copied().chain(
                    constructor
                        .params
                        .iter()
                        .flat_map(|parameter| parameter.annotation_args.iter().flatten().copied()),
                )
            }))
            .chain(
                class
                    .props
                    .iter()
                    .flat_map(|parameter| parameter.annotation_args.iter().flatten().copied()),
            )
    });
    classifier
        .chain(entries)
        .chain(functions)
        .chain(properties)
        .chain(constructors)
}

/// The arguments of the property's, context parameters', accessors', and setter parameter's
/// annotations.
fn property_annotation_arguments(property: &PropDecl) -> impl Iterator<Item = ExprId> + '_ {
    property
        .annotation_args
        .iter()
        .flatten()
        .copied()
        .chain(
            property
                .context_params
                .iter()
                .flat_map(|parameter| parameter.annotation_args.iter().flatten().copied()),
        )
        .chain(
            property
                .getter_annotations
                .iter()
                .chain(
                    property.setter.iter().flat_map(|setter| {
                        setter.annotations.iter().chain(&setter.param_annotations)
                    }),
                )
                .flat_map(|annotation| annotation.arguments.iter().copied()),
        )
}

fn expr_map(reachable: &Reachable) -> (Vec<ExprId>, HashMap<ExprId, ExprId>) {
    let mut old = reachable
        .expressions
        .iter()
        .chain(&reachable.span_only_expressions)
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    old.sort_by_key(|id| id.0);
    let map = old
        .iter()
        .enumerate()
        .map(|(new, old)| (*old, ExprId(new as u32)))
        .collect();
    (old, map)
}

fn stmt_map(reachable: &Reachable) -> (Vec<StmtId>, HashMap<StmtId, StmtId>) {
    let mut old = reachable.statements.iter().copied().collect::<Vec<_>>();
    old.sort_by_key(|id| id.0);
    let map = old
        .iter()
        .enumerate()
        .map(|(new, old)| (*old, StmtId(new as u32)))
        .collect();
    (old, map)
}

fn mapped_expr(map: &HashMap<ExprId, ExprId>, expression: ExprId) -> ExprId {
    map.get(&expression).copied().unwrap_or(MISSING_EXPR)
}

fn mapped_expr_opt(map: &HashMap<ExprId, ExprId>, expression: &mut Option<ExprId>) {
    *expression = expression.map(|expression| mapped_expr(map, expression));
}

fn remap_fun_body(body: &mut FunBody, expressions: &HashMap<ExprId, ExprId>) {
    match body {
        FunBody::Expr(root) | FunBody::Block(root) => *root = mapped_expr(expressions, *root),
        FunBody::None => {}
    }
}

fn remap_params(parameters: &mut [Param], expressions: &HashMap<ExprId, ExprId>) {
    for parameter in parameters {
        mapped_expr_opt(expressions, &mut parameter.default);
        for arguments in &mut parameter.annotation_args {
            for argument in arguments {
                *argument = mapped_expr(expressions, *argument);
            }
        }
    }
}

fn remap_function(function: &mut FunDecl, expressions: &HashMap<ExprId, ExprId>) {
    remap_params(&mut function.params, expressions);
    remap_fun_body(&mut function.body, expressions);
    for arguments in &mut function.annotation_args {
        for argument in arguments {
            *argument = mapped_expr(expressions, *argument);
        }
    }
}

fn remap_property(property: &mut PropDecl, expressions: &HashMap<ExprId, ExprId>) {
    remap_params(&mut property.context_params, expressions);
    mapped_expr_opt(expressions, &mut property.init);
    mapped_expr_opt(expressions, &mut property.delegate);
    if let Some(getter) = &mut property.getter {
        remap_fun_body(getter, expressions);
    }
    if let Some(setter) = &mut property.setter {
        if let Some(body) = &mut setter.body {
            remap_fun_body(body, expressions);
        }
    }
    let accessor_annotations =
        property
            .getter_annotations
            .iter_mut()
            .chain(property.setter.iter_mut().flat_map(|setter| {
                setter
                    .annotations
                    .iter_mut()
                    .chain(&mut setter.param_annotations)
            }));
    for annotation in accessor_annotations {
        for argument in &mut annotation.arguments {
            *argument = mapped_expr(expressions, *argument);
        }
    }
    for arguments in &mut property.annotation_args {
        for argument in arguments {
            *argument = mapped_expr(expressions, *argument);
        }
    }
}

fn remap_type_alias(alias: &mut crate::ast::TypeAliasDecl, expressions: &HashMap<ExprId, ExprId>) {
    for argument in alias.annotation_args.iter_mut().flatten() {
        *argument = mapped_expr(expressions, *argument);
    }
}

fn remap_class(class: &mut ClassDecl, expressions: &HashMap<ExprId, ExprId>) {
    for alias in &mut class.type_aliases {
        remap_type_alias(alias, expressions);
    }
    for arguments in &mut class.annotation_args {
        for argument in arguments {
            *argument = mapped_expr(expressions, *argument);
        }
    }
    for property in &mut class.props {
        mapped_expr_opt(expressions, &mut property.default);
        for arguments in &mut property.annotation_args {
            for argument in arguments {
                *argument = mapped_expr(expressions, *argument);
            }
        }
    }
    for method in &mut class.methods {
        remap_function(method, expressions);
    }
    for property in &mut class.body_props {
        remap_property(property, expressions);
    }
    for initializer in &mut class.init_order {
        if let ClassInit::Block(body) = initializer {
            *body = mapped_expr(expressions, *body);
        }
    }
    for entry in &mut class.enum_entries {
        for arguments in &mut entry.annotation_args {
            for argument in arguments {
                *argument = mapped_expr(expressions, *argument);
            }
        }
        for argument in &mut entry.args {
            *argument = mapped_expr(expressions, *argument);
        }
        for method in &mut entry.methods {
            remap_function(method, expressions);
        }
        for property in &mut entry.props {
            remap_property(property, expressions);
        }
        for initializer in &mut entry.init_order {
            if let ClassInit::Block(body) = initializer {
                *body = mapped_expr(expressions, *body);
            }
        }
    }
    for delegation in &mut class.interface_delegations {
        delegation.value = mapped_expr(expressions, delegation.value);
    }
    for argument in &mut class.base_args {
        *argument = mapped_expr(expressions, *argument);
    }
    for constructor in &mut class.secondary_ctors {
        remap_params(&mut constructor.params, expressions);
        for arguments in &mut constructor.annotation_args {
            for argument in arguments {
                *argument = mapped_expr(expressions, *argument);
            }
        }
        match &mut constructor.delegation {
            CtorDelegation::This(call) | CtorDelegation::Super(call) => {
                for argument in &mut call.args {
                    *argument = mapped_expr(expressions, *argument);
                }
            }
            CtorDelegation::None => {}
        }
        mapped_expr_opt(expressions, &mut constructor.body);
    }
    for arguments in &mut class.primary_ctor_annotation_args {
        for argument in arguments {
            *argument = mapped_expr(expressions, *argument);
        }
    }
}

fn remap_declarations(file: &mut File, expressions: &HashMap<ExprId, ExprId>) {
    for alias in &mut file.type_alias_decls {
        remap_type_alias(alias, expressions);
    }
    for declaration in &mut file.decl_arena {
        match declaration {
            Decl::Fun(function) => remap_function(function, expressions),
            Decl::Class(class) => remap_class(class, expressions),
            Decl::Property(property) => remap_property(property, expressions),
        }
    }
    for (_, arguments) in &mut file.file_annotations {
        for argument in arguments {
            *argument = mapped_expr(expressions, *argument);
        }
    }
    for parameter in file
        .declaration_type_parameter_annotations
        .values_mut()
        .flatten()
    {
        for arguments in &mut parameter.annotation_args {
            for argument in arguments {
                *argument = mapped_expr(expressions, *argument);
            }
        }
    }
    for argument in file.type_annotation_arguments.values_mut().flatten() {
        *argument = mapped_expr(expressions, *argument);
    }
    // An initializer block the compaction drops takes its header with it.
    file.init_blocks = std::mem::take(&mut file.init_blocks)
        .into_iter()
        .filter_map(|(block, mut header)| {
            let block = expressions.get(&block).copied()?;
            for argument in header.annotation_args.iter_mut().flatten() {
                *argument = mapped_expr(expressions, *argument);
            }
            Some((block, header))
        })
        .collect();
}

fn remap_expression(
    expression: &mut Expr,
    expressions: &HashMap<ExprId, ExprId>,
    statements: &HashMap<StmtId, StmtId>,
) {
    let map = |expression| mapped_expr(expressions, expression);
    match expression {
        Expr::IntLit(_)
        | Expr::LongLit(_)
        | Expr::UIntLit(_)
        | Expr::ULongLit(_)
        | Expr::DoubleLit(_)
        | Expr::FloatLit(_)
        | Expr::BoolLit(_)
        | Expr::StringLit(_)
        | Expr::CharLit(_)
        | Expr::NullLit
        | Expr::UnsupportedAnnotationArgument(_)
        | Expr::Name(_)
        | Expr::Break { .. }
        | Expr::Continue { .. } => {}
        Expr::AnnotationArrayLiteral(elements) => {
            elements
                .iter_mut()
                .for_each(|element| *element = map(*element));
        }
        Expr::CallableRef { receiver, .. } => mapped_expr_opt(expressions, receiver),
        Expr::Return { value, .. } => mapped_expr_opt(expressions, value),
        Expr::NotNull { operand }
        | Expr::Throw { operand }
        | Expr::Unary { operand, .. }
        | Expr::Is { operand, .. }
        | Expr::As { operand, .. }
        | Expr::Lambda { body: operand, .. } => *operand = map(*operand),
        Expr::Elvis { lhs, rhs } | Expr::Binary { lhs, rhs, .. } => {
            *lhs = map(*lhs);
            *rhs = map(*rhs);
        }
        Expr::RangeTo { lo, hi, .. } => {
            *lo = map(*lo);
            *hi = map(*hi);
        }
        Expr::IncDec { target, .. } => *target = map(*target),
        Expr::InRange {
            value, start, end, ..
        } => {
            *value = map(*value);
            *start = map(*start);
            *end = map(*end);
        }
        Expr::Member { receiver, .. } => *receiver = map(*receiver),
        Expr::ExtensionAccess { receiver, callable } => {
            *receiver = map(*receiver);
            *callable = map(*callable);
        }
        Expr::Index { array, indices } => {
            *array = map(*array);
            indices.iter_mut().for_each(|index| *index = map(*index));
        }
        Expr::SafeIndex {
            receiver,
            access,
            element,
            indices,
        } => {
            *receiver = map(*receiver);
            *access = map(*access);
            *element = map(*element);
            indices.iter_mut().for_each(|index| *index = map(*index));
        }
        Expr::SafeIndexIncDec {
            receiver,
            access,
            element,
            indices,
            updated,
            ..
        } => {
            *receiver = map(*receiver);
            *access = map(*access);
            *element = map(*element);
            indices.iter_mut().for_each(|index| *index = map(*index));
            *updated = map(*updated);
        }
        Expr::Call { callee, args } => {
            *callee = map(*callee);
            args.iter_mut()
                .for_each(|argument| *argument = map(*argument));
        }
        Expr::SafeCall { receiver, args, .. } => {
            *receiver = map(*receiver);
            if let Some(args) = args {
                args.iter_mut()
                    .for_each(|argument| *argument = map(*argument));
            }
        }
        Expr::Template(parts) => {
            for part in parts {
                if let TemplatePart::Expr(part) = part {
                    *part = map(*part);
                }
            }
        }
        Expr::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            *cond = map(*cond);
            *then_branch = map(*then_branch);
            mapped_expr_opt(expressions, else_branch);
        }
        Expr::Block { stmts, trailing } => {
            stmts.iter_mut().for_each(|statement| {
                *statement = statements
                    .get(statement)
                    .copied()
                    .expect("a retained block must retain each child statement")
            });
            mapped_expr_opt(expressions, trailing);
        }
        Expr::Try {
            body,
            catches,
            finally,
        } => {
            *body = map(*body);
            for catch in catches {
                catch.body = map(catch.body);
            }
            mapped_expr_opt(expressions, finally);
        }
        Expr::When { subject, arms, .. } => {
            mapped_expr_opt(expressions, subject);
            for arm in arms {
                for condition in &mut arm.conditions {
                    *condition = match *condition {
                        WhenCondition::SubjectEquals(expression) => {
                            WhenCondition::SubjectEquals(map(expression))
                        }
                        WhenCondition::Predicate(expression) => {
                            WhenCondition::Predicate(map(expression))
                        }
                    };
                }
                mapped_expr_opt(expressions, &mut arm.guard);
                arm.body = map(arm.body);
            }
        }
    }
}

fn remap_statement(statement: &mut Stmt, expressions: &HashMap<ExprId, ExprId>) {
    let map = |expression| mapped_expr(expressions, expression);
    match statement {
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::IncDec { .. } | Stmt::LocalLateinit { .. } => {}
        Stmt::LocalTypeAlias(alias) => remap_type_alias(alias, expressions),
        Stmt::Local { init, .. }
        | Stmt::Destructure { init, .. }
        | Stmt::Assign { value: init, .. }
        | Stmt::LocalDelegate { delegate: init, .. }
        | Stmt::Expr(init) => *init = map(*init),
        Stmt::Return(value, _) => mapped_expr_opt(expressions, value),
        Stmt::AssignMember {
            receiver, value, ..
        } => {
            *receiver = map(*receiver);
            *value = map(*value);
        }
        Stmt::AssignIndex {
            array,
            indices,
            value,
        } => {
            *array = map(*array);
            indices.iter_mut().for_each(|index| *index = map(*index));
            *value = map(*value);
        }
        Stmt::AssignSafeIndex {
            receiver,
            access,
            element,
            indices,
            value,
        } => {
            *receiver = map(*receiver);
            *access = map(*access);
            *element = map(*element);
            indices.iter_mut().for_each(|index| *index = map(*index));
            *value = map(*value);
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            *cond = map(*cond);
            *body = map(*body);
        }
        Stmt::For { range, body, .. } => {
            range.start = map(range.start);
            range.end = map(range.end);
            *body = map(*body);
        }
        Stmt::ForEach { iterable, body, .. } => {
            *iterable = map(*iterable);
            *body = map(*body);
        }
        Stmt::LocalFun(function) => remap_function(function, expressions),
        Stmt::LocalClass(class) => remap_class(class, expressions),
        Stmt::CompoundAssign { target, value, .. } => {
            *target = map(*target);
            *value = map(*value);
        }
    }
}

fn remap_u32_map<T>(
    old: crate::fx_hash::HashMap<u32, T>,
    expressions: &HashMap<ExprId, ExprId>,
) -> crate::fx_hash::HashMap<u32, T> {
    old.into_iter()
        .filter_map(|(old, value)| expressions.get(&ExprId(old)).map(|new| (new.0, value)))
        .collect()
}

fn remap_u32_set(
    old: crate::fx_hash::HashSet<u32>,
    expressions: &HashMap<ExprId, ExprId>,
) -> crate::fx_hash::HashSet<u32> {
    old.into_iter()
        .filter_map(|old| expressions.get(&ExprId(old)).map(|new| new.0))
        .collect()
}

/// Drop every ordinary parser body while retaining dense syntax for inline bodies and `const`
/// initializers. Header/declaration structures remain available to the temporary legacy adapters.
pub(super) fn compact(file: &mut File) {
    let reachable = collect_pass_one_roots(file);
    let (old_expression_ids, expressions) = expr_map(&reachable);
    let (old_statement_ids, statements) = stmt_map(&reachable);

    let old_expressions = std::mem::take(&mut file.expr_arena);
    let old_expression_spans = std::mem::take(&mut file.expr_spans);
    let old_expression_lines = std::mem::take(&mut file.expr_lines);
    let old_expression_source_lines = std::mem::take(&mut file.expr_source_lines);
    let old_expression_end_lines = std::mem::take(&mut file.expr_end_lines);
    file.expr_arena = old_expression_ids
        .iter()
        .map(|old| {
            if reachable.expressions.contains(old) {
                let mut expression = old_expressions[old.0 as usize].clone();
                remap_expression(&mut expression, &expressions, &statements);
                expression
            } else {
                Expr::Block {
                    stmts: Vec::new(),
                    trailing: None,
                }
            }
        })
        .collect();
    file.expr_spans = old_expression_ids
        .iter()
        .map(|old| old_expression_spans[old.0 as usize])
        .collect();
    file.expr_lines = old_expression_ids
        .iter()
        .map(|old| {
            old_expression_lines
                .get(old.0 as usize)
                .copied()
                .unwrap_or(0)
        })
        .collect();
    file.expr_source_lines = old_expression_ids
        .iter()
        .map(|old| {
            old_expression_source_lines
                .get(old.0 as usize)
                .copied()
                .unwrap_or(0)
        })
        .collect();
    file.expr_end_lines = old_expression_ids
        .iter()
        .map(|old| {
            old_expression_end_lines
                .get(old.0 as usize)
                .copied()
                .unwrap_or(0)
        })
        .collect();

    let old_statements = std::mem::take(&mut file.stmt_arena);
    let old_statement_spans = std::mem::take(&mut file.stmt_spans);
    let old_statement_lines = std::mem::take(&mut file.stmt_lines);
    file.stmt_arena = old_statement_ids
        .iter()
        .map(|old| {
            let mut statement = old_statements[old.0 as usize].clone();
            remap_statement(&mut statement, &expressions);
            statement
        })
        .collect();
    file.stmt_spans = old_statement_ids
        .iter()
        .map(|old| old_statement_spans[old.0 as usize])
        .collect();
    file.stmt_lines = old_statement_ids
        .iter()
        .map(|old| {
            old_statement_lines
                .get(old.0 as usize)
                .copied()
                .unwrap_or(0)
        })
        .collect();

    remap_declarations(file, &expressions);
    file.script_result = file
        .script_result
        .and_then(|old| expressions.get(&old).copied());
    file.script_last_statement = file
        .script_last_statement
        .and_then(|old| statements.get(&old).copied());
    file.retained_expr_spans.clear();
    file.forget_span_index();
    file.return_label_spans.remap(&statements, &expressions);
    file.value_operator_spans =
        remap_u32_map(std::mem::take(&mut file.value_operator_spans), &expressions);
    file.when_subject_variables = remap_u32_set(
        std::mem::take(&mut file.when_subject_variables),
        &expressions,
    );
    file.annotation_arg_names =
        remap_u32_map(std::mem::take(&mut file.annotation_arg_names), &expressions);
    file.call_arg_names = remap_u32_map(std::mem::take(&mut file.call_arg_names), &expressions);
    file.collection_literal_calls = remap_u32_set(
        std::mem::take(&mut file.collection_literal_calls),
        &expressions,
    );
    file.call_arg_name_spans =
        remap_u32_map(std::mem::take(&mut file.call_arg_name_spans), &expressions);
    file.empty_call_open_paren_spans = remap_u32_map(
        std::mem::take(&mut file.empty_call_open_paren_spans),
        &expressions,
    );
    file.exact_member_name_spans = remap_u32_map(
        std::mem::take(&mut file.exact_member_name_spans),
        &expressions,
    );
    file.operator_token_spans =
        remap_u32_map(std::mem::take(&mut file.operator_token_spans), &expressions);
    file.nullable_callable_ref_receivers = remap_u32_set(
        std::mem::take(&mut file.nullable_callable_ref_receivers),
        &expressions,
    );
    file.class_literal_references = remap_u32_set(
        std::mem::take(&mut file.class_literal_references),
        &expressions,
    );
    file.non_adjacent_member_dot_spans = std::mem::take(&mut file.non_adjacent_member_dot_spans)
        .into_iter()
        .filter_map(|(old, span)| expressions.get(&ExprId(old)).map(|new| (new.0, span)))
        .collect();
    file.call_has_trailing_lambda = remap_u32_set(
        std::mem::take(&mut file.call_has_trailing_lambda),
        &expressions,
    );
    file.trailing_call_close_paren_ends = remap_u32_map(
        std::mem::take(&mut file.trailing_call_close_paren_ends),
        &expressions,
    );
    file.infix_calls = remap_u32_set(std::mem::take(&mut file.infix_calls), &expressions);
    file.lambda_only_calls =
        remap_u32_set(std::mem::take(&mut file.lambda_only_calls), &expressions);
    file.call_type_args = remap_u32_map(std::mem::take(&mut file.call_type_args), &expressions);
    file.parenthesized_expression_spans = remap_u32_map(
        std::mem::take(&mut file.parenthesized_expression_spans),
        &expressions,
    );
    file.standalone_type_argument_qualifiers = remap_u32_set(
        std::mem::take(&mut file.standalone_type_argument_qualifiers),
        &expressions,
    );
    file.lambda_param_types =
        remap_u32_map(std::mem::take(&mut file.lambda_param_types), &expressions);
    file.lambda_param_spans =
        remap_u32_map(std::mem::take(&mut file.lambda_param_spans), &expressions);
    file.lambda_parameter_roles = remap_u32_map(
        std::mem::take(&mut file.lambda_parameter_roles),
        &expressions,
    );
    file.lambda_explicit_arrows = remap_u32_set(
        std::mem::take(&mut file.lambda_explicit_arrows),
        &expressions,
    );
    file.anon_fun_lambdas = remap_u32_set(std::mem::take(&mut file.anon_fun_lambdas), &expressions);
    file.anon_fun_expression_bodies = remap_u32_set(
        std::mem::take(&mut file.anon_fun_expression_bodies),
        &expressions,
    );
    file.anon_fun_context_count = remap_u32_map(
        std::mem::take(&mut file.anon_fun_context_count),
        &expressions,
    );
    file.anon_fun_receivers =
        remap_u32_map(std::mem::take(&mut file.anon_fun_receivers), &expressions);
    file.suspend_lambdas = remap_u32_set(std::mem::take(&mut file.suspend_lambdas), &expressions);
    file.unescaped_underscore_names
        .remap_references(&expressions);
    file.callable_reference_provenance = remap_u32_map(
        std::mem::take(&mut file.callable_reference_provenance),
        &expressions,
    );
    file.lambda_lifting_sites =
        remap_u32_map(std::mem::take(&mut file.lambda_lifting_sites), &expressions);
    file.local_lifting_owners =
        remap_u32_map(std::mem::take(&mut file.local_lifting_owners), &expressions);
    file.lambda_labels = remap_u32_map(std::mem::take(&mut file.lambda_labels), &expressions);
    file.lambda_call_labels =
        remap_u32_map(std::mem::take(&mut file.lambda_call_labels), &expressions);
    file.base_arg_names = remap_u32_map(std::mem::take(&mut file.base_arg_names), &expressions);
    file.anon_fun_ret = remap_u32_map(std::mem::take(&mut file.anon_fun_ret), &expressions);
    file.spread_arg_stars = remap_u32_map(std::mem::take(&mut file.spread_arg_stars), &expressions);

    file.incdec_accesses = std::mem::take(&mut file.incdec_accesses)
        .into_iter()
        .filter_map(|(old, access)| {
            let new = expressions.get(&old).copied()?;
            let operands = access
                .operands
                .into_iter()
                .filter_map(|operand| expressions.get(&operand).copied())
                .collect();
            // A postfix update used as a statement intentionally prunes the saved-old-value
            // statement while keeping the access block. That absence changes the compacted
            // record to statement form; it must not discard the whole shared-operand marker.
            let original = access
                .original
                .and_then(|original| statements.get(&original).copied());
            Some((
                new,
                crate::ast::IncDecAccess {
                    operands,
                    value: statements.get(&access.value).copied()?,
                    original,
                    update: statements.get(&access.update).copied()?,
                    store: statements.get(&access.store).copied()?,
                    prefix: access.prefix,
                },
            ))
        })
        .collect();
    file.anonymous_object_classes = std::mem::take(&mut file.anonymous_object_classes)
        .into_iter()
        .filter_map(|(old, declaration)| {
            expressions.get(&old).copied().map(|new| (new, declaration))
        })
        .collect();
    file.local_class_decls = std::mem::take(&mut file.local_class_decls)
        .into_iter()
        .filter_map(|(old, declaration)| {
            statements.get(&old).copied().map(|new| (new, declaration))
        })
        .collect();
    file.local_function_lifting_sites = std::mem::take(&mut file.local_function_lifting_sites)
        .into_iter()
        .filter_map(|(old, site)| statements.get(&old).copied().map(|new| (new, site)))
        .collect();
    file.local_delegates = std::mem::take(&mut file.local_delegates)
        .into_iter()
        .filter_map(|(old, sites)| statements.get(&old).copied().map(|new| (new, sites)))
        .collect();
    file.destructuring.lambda_parameters =
        std::mem::take(&mut file.destructuring.lambda_parameters)
            .into_iter()
            .filter_map(|old| statements.get(&old).copied())
            .collect();
    file.destructuring.loops = std::mem::take(&mut file.destructuring.loops)
        .into_iter()
        .filter_map(|(old, destructure)| {
            Some((
                statements.get(&old).copied()?,
                statements.get(&destructure).copied()?,
            ))
        })
        .collect();
    file.local_class_nested = std::mem::take(&mut file.local_class_nested)
        .into_iter()
        .filter_map(|(old, nested)| statements.get(&old).copied().map(|new| (new, nested)))
        .collect();
    let remap_annotations = |mut annotations: Vec<UseSiteAnnotation>| {
        for annotation in &mut annotations {
            for argument in &mut annotation.arguments {
                *argument = mapped_expr(&expressions, *argument);
            }
        }
        annotations
    };
    file.statement_annotations = std::mem::take(&mut file.statement_annotations)
        .into_iter()
        .filter_map(|(old, annotations)| {
            statements
                .get(&old)
                .copied()
                .map(|new| (new, remap_annotations(annotations)))
        })
        .collect();
    file.expression_annotations = std::mem::take(&mut file.expression_annotations)
        .into_iter()
        .filter_map(|(old, annotations)| {
            expressions
                .get(&old)
                .copied()
                .map(|new| (new, remap_annotations(annotations)))
        })
        .collect();
    file.assignment_target_spans = std::mem::take(&mut file.assignment_target_spans)
        .into_iter()
        .filter_map(|(old, span)| statements.get(&StmtId(old)).map(|new| (new.0, span)))
        .collect();
    file.assignment_member_name_spans = std::mem::take(&mut file.assignment_member_name_spans)
        .into_iter()
        .filter_map(|(old, span)| statements.get(&StmtId(old)).map(|new| (new.0, span)))
        .collect();
    file.assignment_overload_calls = std::mem::take(&mut file.assignment_overload_calls)
        .into_iter()
        .filter_map(|(old, call)| Some((statements.get(&StmtId(old))?.0, *expressions.get(&call)?)))
        .collect();
    file.compound_assignment_read_spans = remap_u32_map(
        std::mem::take(&mut file.compound_assignment_read_spans),
        &expressions,
    );
    file.assignment_target_lines = std::mem::take(&mut file.assignment_target_lines)
        .into_iter()
        .filter_map(|(old, line)| statements.get(&StmtId(old)).map(|new| (new.0, line)))
        .collect();
    file.deferred_val_declarations = std::mem::take(&mut file.deferred_val_declarations)
        .into_iter()
        .filter_map(|old| statements.get(&old).copied())
        .collect();
    file.generated_locals = std::mem::take(&mut file.generated_locals)
        .into_iter()
        .filter_map(|old| statements.get(&old).copied())
        .collect();
    file.statement_labels = std::mem::take(&mut file.statement_labels)
        .into_iter()
        .filter_map(|(old, label)| statements.get(&old).copied().map(|new| (new, label)))
        .collect();
    file.destructuring.source_properties =
        std::mem::take(&mut file.destructuring.source_properties)
            .into_iter()
            .filter_map(|(old, properties)| {
                statements.get(&StmtId(old)).map(|new| (new.0, properties))
            })
            .collect();
    file.destructuring.entry_types = std::mem::take(&mut file.destructuring.entry_types)
        .into_iter()
        .filter_map(|(old, entry_types)| {
            statements.get(&StmtId(old)).map(|new| (new.0, entry_types))
        })
        .collect();
    file.local_property_context_params = std::mem::take(&mut file.local_property_context_params)
        .into_iter()
        .filter_map(|(old, mut parameters)| {
            statements.get(&old).copied().map(|new| {
                remap_params(&mut parameters, &expressions);
                (new, parameters)
            })
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_class_check_retains_enclosing_annotation_arguments() {
        let source = "@Suppress(\"INVISIBLE_MEMBER\", \"INVISIBLE_REFERENCE\")\n\
            class Owner {\n\
            \x20 private inline fun value(): Int = 1\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let Decl::Class(class) = file.decl(file.decls[0]) else {
            panic!("expected class declaration");
        };
        let arguments = class.annotation_args[0].clone();
        assert_eq!(arguments.len(), 2);
        assert!(arguments
            .iter()
            .all(|argument| (argument.0 as usize) < file.expr_arena.len()));
        assert_eq!(
            arguments
                .iter()
                .map(|argument| file.const_string_value(*argument).unwrap().to_lossy())
                .collect::<Vec<_>>(),
            ["INVISIBLE_MEMBER", "INVISIBLE_REFERENCE"],
        );
    }

    #[test]
    fn default_owning_class_retains_super_arguments_and_delegation_values() {
        // The SignatureDefaults pass re-enters a class that owns any default and evaluates its
        // primary-constructor header (`super(…)` arguments, interface-delegation values); those
        // expressions must survive compaction.
        let source = "interface Iface { fun f(): Int }\n\
            open class Base(val n: Int)\n\
            class Impl : Iface { override fun f(): Int = 1 }\n\
            class Deleg private constructor(val p: Impl) : Base(1), Iface by p {\n\
            \x20 constructor(s: String = \"d\") : this(Impl())\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let deleg = file
            .decl_arena
            .iter()
            .find_map(|declaration| match declaration {
                Decl::Class(class) if class.name == "Deleg" => Some(class),
                _ => None,
            })
            .expect("Deleg class");
        assert!(
            deleg
                .base_args
                .iter()
                .all(|argument| (argument.0 as usize) < file.expr_arena.len()),
            "super-constructor arguments must be retained",
        );
        assert!(
            deleg
                .interface_delegations
                .iter()
                .all(|delegation| (delegation.value.0 as usize) < file.expr_arena.len()),
            "interface-delegation values must be retained",
        );
    }

    #[test]
    fn declaration_fragment_retains_the_setter_parameter_annotation_argument() {
        let source = r#"
annotation class Label(val value: String)
@setparam:Label("property site")
var subject: Int = 0
    @Label("setter site")
    set(@Label("value parameter") value) { field = value }
"#;
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let Decl::Property(property) = file.decl(file.decls[1]) else {
            panic!("expected annotated property");
        };
        let setter = property.setter.as_ref().unwrap();
        let expressions = [
            property.annotation_args[0][0],
            setter.annotations[0].arguments[0],
            setter.param_annotations[0].arguments[0],
        ];
        for (expression, expected) in
            expressions
                .into_iter()
                .zip(["property site", "setter site", "value parameter"])
        {
            assert_eq!(
                file.const_string_value(expression).unwrap().to_lossy(),
                expected
            );
        }
    }

    #[test]
    fn classifier_annotation_publication_retains_only_its_argument_fragment() {
        let source = "annotation class Label(val value: String)\n\
            @Label(\"kept\") class Subject { fun discarded(): String = \"body\" }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert!(has_declaration_annotation_arguments(&file));

        compact(&mut file);

        let subject = file
            .decl_arena
            .iter()
            .find_map(|declaration| match declaration {
                Decl::Class(class) if class.name == "Subject" => Some(class),
                _ => None,
            })
            .expect("subject class");
        let argument = subject.annotation_args[0][0];
        assert_eq!(
            file.const_string_value(argument)
                .expect("retained annotation string")
                .to_lossy(),
            "kept",
        );
        assert!(matches!(
            subject.methods[0].body,
            FunBody::Expr(MISSING_EXPR)
        ));
        assert_eq!(file.expr_arena.len(), 1);
    }

    #[test]
    fn method_annotation_arguments_are_retained_without_the_method_body() {
        let source = "class Subject {\n\
            \x20 @Deprecated(\"gone\", level = DeprecationLevel.HIDDEN)\n\
            \x20 fun hidden(): String = \"body\"\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert!(has_declaration_annotation_arguments(&file));

        compact(&mut file);

        let Decl::Class(class) = file.decl(file.decls[0]) else {
            panic!("expected class declaration");
        };
        let arguments = &class.methods[0].annotation_args[0];
        assert_eq!(arguments.len(), 2);
        assert!(arguments
            .iter()
            .all(|argument| (argument.0 as usize) < file.expr_arena.len()));
        assert_eq!(
            file.const_string_value(arguments[0])
                .expect("retained deprecation message")
                .to_lossy(),
            "gone",
        );
        assert!(matches!(class.methods[0].body, FunBody::Expr(MISSING_EXPR)));
    }

    #[test]
    fn explicit_type_argument_syntax_remaps_with_its_retained_expression_owner() {
        let source = "fun discarded() = Gone<String>.value\n\
            inline fun kept() = E<Int>.entries\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert_eq!(file.call_type_args.len(), 2);

        compact(&mut file);

        assert_eq!(file.call_type_args.len(), 1);
        let (&owner, syntax) = file
            .call_type_args
            .iter()
            .next()
            .expect("retained explicit type-argument syntax");
        assert!((owner as usize) < file.expr_arena.len());
        assert!(matches!(file.expr(ExprId(owner)), Expr::Name(name) if name == "E"));
        assert_eq!(syntax.arguments.len(), 1);
        assert_eq!(syntax.arguments[0].name, "Int");
        assert_eq!(
            &source[syntax.span.lo as usize..syntax.span.hi as usize],
            "<Int>",
        );
    }

    #[test]
    fn standalone_type_argument_marker_remaps_with_its_retained_expression_owner() {
        let source = "fun discarded() = Gone<String>\n\
            inline fun kept() = Unit<Int>\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert_eq!(file.standalone_type_argument_qualifiers.len(), 2);

        compact(&mut file);

        assert_eq!(file.standalone_type_argument_qualifiers.len(), 1);
        let &owner = file
            .standalone_type_argument_qualifiers
            .iter()
            .next()
            .expect("retained standalone qualifier syntax");
        assert!((owner as usize) < file.expr_arena.len());
        assert!(matches!(file.expr(ExprId(owner)), Expr::Name(name) if name == "Unit"));
        assert_eq!(file.call_type_args[&owner].arguments[0].name, "Int");
    }

    #[test]
    fn lambda_parameter_roles_and_destructuring_entry_types_remap_across_compaction() {
        let source = "fun discarded() {\n\
            \x20 val f: (Pair<Int, String>, Int) -> Int = { (a: Int, _), _ -> a }\n\
            }\n\
            fun kept(f: (Pair<Int, String>, Int) -> String = { (a: Int, b: String), _ -> \"$a:$b\" }): String =\n\
            \x20 f(Pair(1, \"ok\"), 0)\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert_eq!(file.lambda_parameter_roles.len(), 2);
        assert_eq!(file.destructuring.entry_types.len(), 2);

        compact(&mut file);

        assert_eq!(file.lambda_parameter_roles.len(), 1);
        let (&lambda_id, roles) = file
            .lambda_parameter_roles
            .iter()
            .next()
            .expect("retained lambda parameter roles");
        assert!((lambda_id as usize) < file.expr_arena.len());
        assert!(matches!(file.expr(ExprId(lambda_id)), Expr::Lambda { .. }));
        assert_eq!(
            roles,
            &vec![
                crate::ast::LambdaParameterRole::Destructured,
                crate::ast::LambdaParameterRole::Unused,
            ],
        );

        assert_eq!(file.destructuring.entry_types.len(), 1);
        let (&destructure_id, entry_types) = file
            .destructuring
            .entry_types
            .iter()
            .next()
            .expect("retained destructuring entry types");
        assert!((destructure_id as usize) < file.stmt_arena.len());
        assert!(matches!(
            file.stmt(StmtId(destructure_id)),
            Stmt::Destructure { .. }
        ));
        let names: Vec<Option<&str>> = entry_types
            .iter()
            .map(|ty| ty.as_ref().map(|ty| ty.name.as_str()))
            .collect();
        assert_eq!(names, vec![Some("Int"), Some("String")]);
    }

    #[test]
    fn when_subject_variables_and_class_literal_references_remap_across_compaction() {
        let source = "fun discarded(): Any = when (val x = 1) { else -> String::class }\n\
            inline fun kept(v: Int): String = when (val y = v) { else -> Int::class.simpleName ?: \"\" }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert_eq!(file.when_subject_variables.len(), 2);
        assert_eq!(file.class_literal_references.len(), 2);

        compact(&mut file);

        assert_eq!(file.when_subject_variables.len(), 1);
        let &when_id = file
            .when_subject_variables
            .iter()
            .next()
            .expect("retained when subject variable");
        assert!((when_id as usize) < file.expr_arena.len());
        assert!(matches!(file.expr(ExprId(when_id)), Expr::When { .. }));

        assert_eq!(file.class_literal_references.len(), 1);
        let &class_ref_id = file
            .class_literal_references
            .iter()
            .next()
            .expect("retained class literal reference");
        assert!((class_ref_id as usize) < file.expr_arena.len());
        assert!(matches!(
            file.expr(ExprId(class_ref_id)),
            Expr::CallableRef { name, .. } if name == "class"
        ));
    }

    #[test]
    fn enum_entry_inline_accessors_are_retained_without_sibling_bodies() {
        let source = "enum class E(val x: Int) {\n\
            \x20 A(1) {\n\
            \x20   val sibling = 9\n\
            \x20   var backing = 0\n\
            \x20   inline var prop: Int\n\
            \x20     get() = 42\n\
            \x20     set(value) { backing = value }\n\
            \x20 }\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let Decl::Class(class) = file.decl(file.decls[0]) else {
            panic!("expected enum declaration");
        };
        let entry = &class.enum_entries[0];
        assert_eq!(entry.args, vec![MISSING_EXPR]);
        assert_eq!(entry.props[0].init, Some(MISSING_EXPR));
        assert_eq!(entry.props[1].init, Some(MISSING_EXPR));
        let prop = &entry.props[2];
        let Some(FunBody::Expr(getter_root)) = prop.getter else {
            panic!("expected inline expression getter");
        };
        assert!((getter_root.0 as usize) < file.expr_arena.len());
        let Some(FunBody::Block(setter_root)) = prop.setter.as_ref().and_then(|s| s.body.as_ref())
        else {
            panic!("expected inline block setter");
        };
        assert!((setter_root.0 as usize) < file.expr_arena.len());
    }

    #[test]
    fn enum_entry_member_annotation_arguments_are_retained_without_bodies() {
        let source = "annotation class Ann(val value: String)\n\
            enum class E {\n\
            \x20 A {\n\
            \x20   @Ann(\"method\")\n\
            \x20   fun f(@Ann(\"param\") p: Int): String = \"discarded\"\n\
            \x20   @Ann(\"prop\")\n\
            \x20   var x: Int = 1\n\
            \x20     @Ann(\"getter\") get() = 2\n\
            \x20     @Ann(\"setter\") set(@Ann(\"setparam\") v) {}\n\
            \x20 }\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        assert!(has_declaration_annotation_arguments(&file));

        compact(&mut file);

        let enum_decl = file
            .decl_arena
            .iter()
            .find_map(|declaration| match declaration {
                Decl::Class(class) if class.name == "E" => Some(class),
                _ => None,
            })
            .expect("enum declaration");
        let entry = &enum_decl.enum_entries[0];
        assert!(matches!(entry.methods[0].body, FunBody::Expr(MISSING_EXPR)));
        assert_eq!(entry.props[0].init, Some(MISSING_EXPR));
        let setter = entry.props[0].setter.as_ref().unwrap();
        let retained = [
            entry.methods[0].annotation_args[0][0],
            entry.methods[0].params[0].annotation_args[0][0],
            entry.props[0].annotation_args[0][0],
            entry.props[0].getter_annotations[0].arguments[0],
            setter.annotations[0].arguments[0],
            setter.param_annotations[0].arguments[0],
        ];
        for (expression, expected) in retained
            .into_iter()
            .zip(["method", "param", "prop", "getter", "setter", "setparam"])
        {
            assert!((expression.0 as usize) < file.expr_arena.len());
            assert_eq!(
                file.const_string_value(expression).unwrap().to_lossy(),
                expected,
            );
        }
    }

    #[test]
    fn safe_index_incdec_updated_is_retained_and_remapped_in_inline_function() {
        let source = "class Box(var x: Int) {\n\
            \x20 operator fun get(i: Int) = x\n\
            \x20 operator fun set(i: Int, v: Int) { x = v }\n\
            }\n\
            class Holder(val b: Box)\n\
            fun discarded(h: Holder?) { h?.b[0]++ }\n\
            inline fun kept(h: Holder?): Int {\n\
            \x20 h?.b[0]++\n\
            \x20 return h?.b?.get(0) ?: -1\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let updated_ids = file
            .expr_arena
            .iter()
            .filter_map(|expr| match expr {
                Expr::SafeIndexIncDec { updated, .. } => Some(*updated),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(updated_ids.len(), 1);
        assert!((updated_ids[0].0 as usize) < file.expr_arena.len());
    }

    #[test]
    fn enum_entry_init_block_preserves_span_while_dropping_body_statements() {
        let source = "enum class E {\n\
            \x20 A {\n\
            \x20   val x: Int\n\
            \x20   init { val local = 1; x = local }\n\
            \x20 }\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);
        let original_block = match file.decl(file.decls[0]) {
            Decl::Class(class) => class.enum_entries[0]
                .init_order
                .iter()
                .find_map(|step| match step {
                    ClassInit::Block(block) => Some(*block),
                    ClassInit::PropInit(_) => None,
                })
                .expect("expected init block"),
            _ => panic!("expected enum class"),
        };
        let original_span = file
            .expr_span(original_block)
            .expect("init block must have a source span before compaction");

        compact(&mut file);

        assert!(file.stmt_arena.is_empty());
        let Decl::Class(class) = file.decl(file.decls[0]) else {
            panic!("expected enum class");
        };
        let compacted_block = class.enum_entries[0]
            .init_order
            .iter()
            .find_map(|step| match step {
                ClassInit::Block(block) => Some(*block),
                ClassInit::PropInit(_) => None,
            })
            .expect("expected init block");
        assert_eq!(file.expr_span(compacted_block), Some(original_span));
        assert!(matches!(
            file.expr(compacted_block),
            Expr::Block {
                stmts,
                trailing: None
            } if stmts.is_empty()
        ));

        let mut ids = crate::fir::DeclarationIds::default();
        let mut names = crate::fir::LookupNames::default();
        let (stubs, _) = crate::fir::extract_file_stubs_for_stable_binding(
            &file,
            crate::fir::SourceFileId::from_raw(0),
            &mut ids,
            &mut names,
        );
        let init_stub = stubs
            .iter()
            .find(|stub| stub.kind == crate::fir::DeclarationKind::Initializer)
            .expect("enum-entry initializer stub");
        assert_eq!(init_stub.range, original_span);
    }

    #[test]
    fn local_classifier_inline_member_retains_enclosing_lexical_unit_and_property_initializer() {
        let source = "\
            fun unrelated(): String = \"dropped_sibling\"\n\
            fun host(): String {\n\
                val outer = \"outer_val\"\n\
                val helper = object {\n\
                    var acc = \"init_prop\"\n\
                    private inline fun <T> withScope(block: () -> T): T {\n\
                        val saved = acc\n\
                        acc = \"reset\"\n\
                        return try {\n\
                            block()\n\
                        } finally {\n\
                            acc = saved\n\
                        }\n\
                    }\n\
                    fun run(): String = withScope { outer }\n\
                }\n\
                return helper.run()\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let strings = (0..file.expr_arena.len())
            .filter_map(|index| {
                file.const_string_value(ExprId(index as u32))
                    .map(|value| value.to_lossy())
            })
            .collect::<Vec<_>>();
        assert!(
            strings.iter().any(|value| value == "outer_val"),
            "expected outer local initializer to survive compaction: {strings:?}"
        );
        assert!(
            strings.iter().any(|value| value == "init_prop"),
            "expected local-class property initializer to survive compaction: {strings:?}"
        );
        assert!(
            strings.iter().any(|value| value == "reset"),
            "expected inline method literal to survive compaction: {strings:?}"
        );
        assert!(
            !strings.iter().any(|value| value == "dropped_sibling"),
            "unrelated top-level body must still be dropped: {strings:?}"
        );
    }

    #[test]
    fn non_local_nested_class_inline_member_drops_unrelated_outer_ordinary_body() {
        let source = "\
            class Outer {\n\
                fun unrelated(): String = \"dropped_outer\"\n\
                class Nested {\n\
                    inline fun kept(): String = \"kept_nested\"\n\
                }\n\
            }\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let mut file =
            crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(!diagnostics.has_errors(), "{:#?}", diagnostics.diags);

        compact(&mut file);

        let strings = (0..file.expr_arena.len())
            .filter_map(|index| {
                file.const_string_value(ExprId(index as u32))
                    .map(|value| value.to_lossy())
            })
            .collect::<Vec<_>>();
        assert!(
            strings.iter().any(|value| value == "kept_nested"),
            "expected nested inline body to survive compaction: {strings:?}"
        );
        assert!(
            !strings.iter().any(|value| value == "dropped_outer"),
            "non-local nested inline class must not retain unrelated outer method: {strings:?}"
        );
    }
}
