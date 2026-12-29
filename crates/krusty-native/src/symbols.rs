//! The symbol each class and function of a file is emitted under.
//!
//! Every symbol a program defines shares one namespace with the runtime's, so a name is handed out
//! only once it is free of both: the runtime's own symbols are reserved first, and a repeat gets a
//! numbered suffix whose own spelling is checked in turn.

use krusty::backend::instance_links::InstanceEntry;
use krusty::backend::DependencyExportSignatures;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::IrFile;
use krusty::types::TypeName;

/// A symbol-safe spelling of a Kotlin name: every non-alphanumeric character becomes `_`.
/// Symbol both files of a module use for one top-level function.
///
/// The id is the checked callable identity, so the file that defines the function and the file
/// that calls it name the same symbol without seeing each other's lowering. A suffix would break
/// that: the caller has no way to know a collision the defining file resolved locally.
pub(super) fn module_function_symbol(
    module_name: &str,
    callable: krusty::fir::CallableId,
) -> String {
    format!(
        "kt_mod_{}_{}",
        module_namespace(module_name),
        callable.raw()
    )
}

/// Injective target spelling of a source-module identity.
pub(super) fn module_namespace(module_name: &str) -> String {
    let mut namespace = String::new();
    mangle_name(&mut namespace, module_name);
    namespace
}

/// Symbol of the getter entry point of a property one file of a module declares and another uses.
///
/// Same rule as [`module_function_symbol`]: the id is the checked property identity, so the file
/// that declares the property and the file that reads it name one symbol without seeing each
/// other's lowering. A `var`'s setter is [`module_property_setter_symbol`].
pub(super) fn module_property_getter_symbol(
    module_name: &str,
    property: krusty::fir::PropertyId,
) -> String {
    format!(
        "kt_modprop_get_{}_{}",
        module_namespace(module_name),
        property.raw()
    )
}

/// Symbol of the setter entry point of a module `var`; see [`module_property_getter_symbol`].
pub(super) fn module_property_setter_symbol(
    module_name: &str,
    property: krusty::fir::PropertyId,
) -> String {
    format!(
        "kt_modprop_set_{}_{}",
        module_namespace(module_name),
        property.raw()
    )
}

/// Symbol of a source-written accessor of an extension or context property no other file of the
/// module calls (another file reaches none of them). The accessor is a function of the declaring
/// file, but its name is the checked property identity: the spelling `getX` alone is shared by
/// every overload of `x` and by same-named properties of the module's other files, which are
/// lowered without seeing this one and would otherwise export the same strong symbol.
pub(super) fn module_property_accessor_symbol(
    module_name: &str,
    property: krusty::fir::PropertyId,
    setter: bool,
) -> String {
    format!(
        "kt_modprop_{}_{}_{}",
        if setter { "setter" } else { "getter" },
        module_namespace(module_name),
        property.raw()
    )
}

/// The declaration identity every reference to a module property shares, whichever of the
/// module's files writes it.
pub(super) fn property_reference_symbol(
    module_name: &str,
    property: krusty::fir::PropertyId,
) -> String {
    format!(
        "kt_property_reference_{}_{}",
        module_namespace(module_name),
        property.raw()
    )
}

/// Program-wide identity of a selected source constructor declaration.
pub(super) fn constructor_reference_symbol(
    module_name: &str,
    declaration: krusty::fir::DeclarationId,
) -> String {
    format!(
        "kt_constructor_reference_{}_{}",
        module_namespace(module_name),
        declaration.raw()
    )
}

/// Symbols of the entry points that box a value of a module value class and read one back, which
/// the file declaring the class defines for every other file of the module. Named from the exact
/// source module and class's qualified name, which both files hold, and not from anything either
/// file interned.
pub(super) fn module_value_box_symbols(
    module_name: &str,
    classifier: krusty::types::TypeName,
) -> (String, String) {
    let mut name = String::new();
    mangle_name(&mut name, &classifier.render());
    let namespace = module_namespace(module_name);
    (
        format!("kt_modvbox_{namespace}_{name}"),
        format!("kt_modvunbox_{namespace}_{name}"),
    )
}

/// Symbol of the runtime type descriptor of a named source class, which the declaring file
/// defines and every other file of the module names in a type check, a cast or a `catch`. Named
/// from the exact source module and the class's qualified name, which every file holds.
pub(super) fn module_descriptor_symbol(
    module_name: &str,
    classifier: krusty::types::TypeName,
) -> String {
    let mut symbol = format!("kt_modtype_{}_", module_namespace(module_name));
    mangle_name(&mut symbol, &classifier.render());
    symbol
}

/// Letters and digits stand for themselves; every other character, `_` included, is `_<hex>_`.
fn mangle_name(out: &mut String, text: &str) {
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character);
        } else {
            out.push_str(&format!("_{:x}_", character as u32));
        }
    }
}

/// Symbol of the default-argument entry another file calls when it leaves arguments of a
/// top-level function out, by the identity the entry is published under: the function's whole
/// parameter frame followed by a mask of the omitted ordinals. See
/// `krusty::backend::default_arguments`.
pub(super) fn module_default_symbol(
    module_name: &str,
    callable: krusty::fir::CallableId,
) -> String {
    format!(
        "kt_mod_{}_{}__defaults",
        module_namespace(module_name),
        callable.raw()
    )
}

/// Symbol of a file's once-only top-level initializer. Both the file and any caller in the module
/// derive it from the source-file identity, the same way [`module_function_symbol`] is derived.
pub(super) fn file_init_symbol(module_name: &str, source: krusty::fir::SourceFileId) -> String {
    format!(
        "kt_fileinit_{}_{}",
        module_namespace(module_name),
        source.raw()
    )
}

pub(super) fn c_identifier(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character);
        } else {
            out.push('_');
        }
    }
    out
}

/// Kotlin overloads share a name and C has no overloading, so a repeat gets a suffix. The suffixed
/// spelling is itself checked for collisions: a file declaring both `greet` and `greet__1` would
/// otherwise hand two functions the same symbol, and the linker would silently pick one of them.
/// Classes draw from the same pool as functions because their descriptors and constructors are
/// ordinary C objects too: a class `X` and a top-level function `type_X` must not both become
/// `kt_type_X`.
pub(super) struct Symbols {
    /// The module-qualified, unique base name of each class, from which
    /// `struct kt_class_<base>`, `kt_type_<base>`, `kt_<base>__init` and the struct members
    /// `<base>_f<i>` derive.
    pub classes: Vec<String>,
    /// C symbol per IR function index.
    pub functions: Vec<String>,
    /// Per IR function index, whether its symbol is the module symbol another file of the module
    /// calls it by.
    pub cross_file: Vec<bool>,
}

fn class_symbol_family(base: &str) -> [String; 9] {
    [
        format!("kt_type_{base}"),
        format!("kt_vtable_{base}"),
        format!("kt_refs_{base}"),
        format!("kt_{base}__init"),
        format!("kt_singleton_{base}"),
        format!("kt_singleton_{base}_get"),
        format!("kt_{base}__statics"),
        format!("kt_{base}__companion"),
        format!("kt_{base}__statics_after_companion"),
    ]
}

/// The symbol an object's instance slot is linked under, from the symbol of the entry that
/// answers its instance.
pub(super) fn singleton_slot_symbol(entry: &str) -> String {
    format!("{entry}__slot")
}

/// The slot symbol of each object another file reads, by the object. `instances` holds the linked
/// symbol of each of `exports`' instance entries, in the same order, and the declaring and the
/// reading file both derive the slot's name from that one link.
pub(super) fn singleton_slot_exports(
    exports: &DependencyExportSignatures,
    instances: &[(krusty::ir::FunId, String)],
) -> HashMap<TypeName, String> {
    exports
        .instance_entries()
        .iter()
        .zip(instances)
        .filter_map(|((instance, _), (_, symbol))| match instance {
            InstanceEntry::Object(classifier) => Some((*classifier, singleton_slot_symbol(symbol))),
            _ => None,
        })
        .collect()
}

/// One step of initializing a class, as another file of the module reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClassActivationEntry {
    /// Runs the class's own statics written before its companion object.
    Statics,
    /// Runs the class's own statics written after its companion object.
    StaticsAfterCompanion,
    /// Initializes the class's companion object.
    Companion,
}

/// Symbol of the entry another file of the module calls for one step of initializing `class`.
///
/// Like [`module_function_symbol`], both files derive it from the module and the class's
/// resolved identity, so neither needs the other's lowering to agree on it.
pub(super) fn module_class_activation_symbol(
    module_name: &str,
    class: krusty::types::TypeName,
    entry: ClassActivationEntry,
) -> String {
    // Boundary conversion: a symbol spelling.
    let base = module_class_symbol_base(module_name, &class.render());
    match entry {
        ClassActivationEntry::Statics => format!("kt_{base}__statics"),
        ClassActivationEntry::Companion => format!("kt_{base}__companion"),
        ClassActivationEntry::StaticsAfterCompanion => {
            format!("kt_{base}__statics_after_companion")
        }
    }
}

/// Collision-free base of every symbol owned by a source class.
///
/// Classifiers may have the same qualified spelling in independent modules, especially for
/// `internal` declarations. Their descriptors, vtables, constructors and exported member entry
/// points therefore share this exact source-module namespace rather than a process-global FQN.
fn module_class_symbol_base(module_name: &str, fq_name: &str) -> String {
    let mut base = format!("mod_{}_", module_namespace(module_name));
    mangle_name(&mut base, fq_name);
    base
}

pub(super) fn symbols(
    ir: &IrFile,
    module_name: &str,
    source: krusty::fir::SourceFileId,
    reserved: HashSet<String>,
) -> Symbols {
    // The runtime's own symbols are taken before any of the program's are handed out. A Kotlin
    // `fun cast(value: Any)` would otherwise be named `kt_cast`, which the runtime already defines,
    // and the link fails with a duplicate symbol that says nothing about the Kotlin name behind it.
    let mut taken: HashSet<String> = reserved;
    // Reserved before `unique` is built: that closure borrows `taken`, so these inserts cannot
    // follow it. Every function another file can name uses the callable id: a top-level function,
    // and a member, which another file calls directly when dispatch cannot select a different body.
    let mut functions = vec![String::new(); ir.functions.len()];
    let mut cross_file = vec![false; ir.functions.len()];
    for (callable, function) in &ir.checked_callable_functions {
        let index = *function as usize;
        let Some(declared) = ir.functions.get(index) else {
            continue;
        };
        // A member of a local or anonymous class is reachable from no other file. Its callable
        // identity can also be realized in more than one file, when an inline function that
        // declares the class is expanded into a caller, so it keeps a per-file name.
        if let Some(owner) = declared.dispatch_receiver {
            let named = ir
                .class_id_by_name(owner)
                .is_some_and(|class| !krusty::backend::is_declared_in_executable_code(ir, class));
            if !named {
                continue;
            }
        }
        let symbol = module_function_symbol(module_name, *callable);
        taken.insert(symbol.clone());
        functions[index] = symbol;
        cross_file[index] = true;
    }
    // A default-argument entry another file calls is named by the identity it is published under,
    // like the function it fills the defaults of.
    let mut default_entries = ir.default_entries.iter().collect::<Vec<_>>();
    default_entries.sort_unstable();
    let mut declarations = krusty::fx_hash::HashMap::default();
    for (&declaration, &entry) in default_entries {
        declarations.insert(entry, declaration);
        if let Some(&identity) =
            krusty::backend::default_arguments::published_identities(ir, declaration).first()
        {
            let symbol = module_default_symbol(module_name, identity);
            taken.insert(symbol.clone());
            functions[entry as usize] = symbol;
            cross_file[entry as usize] = true;
        }
    }
    let dispatched = ir
        .dispatch_entries()
        .iter()
        .map(|(&declaration, &entry)| (entry, declaration))
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    // A property's entry points are synthesized from its identity rather than being entries in
    // `functions`. Reserving them keeps a function from being handed the same spelling.
    for property in ir
        .checked_properties
        .keys()
        .chain(ir.referenced_module_properties.keys())
    {
        taken.insert(module_property_getter_symbol(module_name, *property));
        taken.insert(module_property_setter_symbol(module_name, *property));
    }
    // A top-level accessor is named by the property it realizes, which is unique in the module.
    for (property, layout) in &ir.local_property_layouts {
        let krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. } = layout
        else {
            continue;
        };
        let accessors =
            std::iter::once((*getter, false)).chain(setter.map(|setter| (setter, true)));
        for (function, is_setter) in accessors {
            let Some(slot) = functions.get_mut(function as usize) else {
                continue;
            };
            if slot.is_empty() {
                let symbol = module_property_accessor_symbol(module_name, *property, is_setter);
                taken.insert(symbol.clone());
                *slot = symbol;
            }
        }
    }
    // The body of an interface property accessor is the default a class of another file of the
    // module reaches through its interface table, so it is named by the property it implements
    // and exported, as an interface function's body is by its callable.
    for (function, property, is_setter) in
        krusty::backend::class_tables::planned_itable::interface_accessor_bodies(ir)
    {
        let symbol = module_property_accessor_symbol(module_name, property, is_setter);
        taken.insert(symbol.clone());
        functions[function as usize] = symbol;
        cross_file[function as usize] = true;
    }
    let mut unique = |base: String, family: &dyn Fn(&str) -> Vec<String>| -> String {
        let mut candidate = base.clone();
        let mut ordinal = 0;
        loop {
            let names = family(&candidate);
            if names.iter().all(|name| !taken.contains(name)) {
                taken.extend(names);
                return candidate;
            }
            ordinal += 1;
            candidate = format!("{base}__{ordinal}");
        }
    };

    // Classes first: a class reserves a whole family of names, and a function only one.
    let classes: Vec<String> = ir
        .classes
        .iter()
        .map(|class| {
            unique(
                module_class_symbol_base(module_name, &class.fq_name()),
                &|base| class_symbol_family(base).to_vec(),
            )
        })
        .collect();

    let namespace = module_namespace(module_name);
    let package = ir
        .package
        .as_deref()
        .map(c_identifier)
        .filter(|package| !package.is_empty());
    // Methods are named by their class, then everything else by the package. A slot filled above
    // is a cross-file symbol and stays.
    for (class, base) in ir.classes.iter().zip(&classes) {
        for &fid in &class.methods {
            if !functions[fid as usize].is_empty() {
                continue;
            }
            let function = &ir.functions[fid as usize];
            let method = format!("kt_{base}_{}", c_identifier(&function.name));
            functions[fid as usize] = unique(method, &|name| vec![name.to_string()]);
        }
    }
    for (index, function) in ir.functions.iter().enumerate() {
        if !functions[index].is_empty() {
            continue;
        }
        // An entry no other file calls is named after the declaration it fills the defaults of,
        // or dispatches to, whose symbol is already unique in the module. A compiler-generated
        // name alone is not: two files of one module can each generate the same one.
        if let Some(&declaration) = declarations.get(&(index as krusty::ir::FunId)) {
            let base = format!("{}__defaults", functions[declaration as usize]);
            functions[index] = unique(base, &|name| vec![name.to_string()]);
            continue;
        }
        // An entry constructing a class, or answering its object, is named after that class.
        if let Some(&class) = ir.construction_entries().get(&(index as krusty::ir::FunId)) {
            let base = format!(
                "kt_{}_{}",
                classes[class as usize],
                c_identifier(&function.name)
            );
            functions[index] = unique(base, &|name| vec![name.to_string()]);
            continue;
        }
        if let Some(&declaration) = dispatched.get(&(index as krusty::ir::FunId)) {
            let base = format!("{}__dispatch", functions[declaration as usize]);
            functions[index] = unique(base, &|name| vec![name.to_string()]);
            continue;
        }
        // Generated members can have a declared receiver without being source methods in the
        // class inventory. Their owner, not the generated name alone, keeps independent files of
        // one module from exporting the same symbol.
        if let Some(class) = function
            .dispatch_receiver
            .and_then(|owner| ir.class_id_by_name(owner))
        {
            let base = format!(
                "kt_{}_{}",
                classes[class as usize],
                c_identifier(&function.name)
            );
            functions[index] = unique(base, &|name| vec![name.to_string()]);
            continue;
        }
        // Local and compiler-generated functions have no checked callable identity. They still
        // belong to one source file of one source module: independently analyzed dependencies
        // restart their local function ids, and two files of a module are lowered without seeing
        // each other, so a lambda an inline function declares and the copy of it expanded into a
        // caller in another file would otherwise export identical strong symbols at the link.
        let file = source.raw();
        let base = match &package {
            Some(package) => format!(
                "kt_modlocal_{namespace}_{file}_{package}_{}",
                c_identifier(&function.name)
            ),
            None => format!(
                "kt_modlocal_{namespace}_{file}_{}",
                c_identifier(&function.name)
            ),
        };
        functions[index] = unique(base, &|name| vec![name.to_string()]);
    }
    Symbols {
        classes,
        functions,
        cross_file,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::IrFunction;
    use krusty::types::Ty;

    fn file(index: u32) -> krusty::fir::SourceFileId {
        krusty::fir::SourceFileId::from_raw(index)
    }

    fn fallback_function(name: &str) -> IrFile {
        let mut ir = IrFile::default();
        ir.package = Some("sample".to_string());
        ir.functions.push(IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir
    }

    #[test]
    fn generated_members_use_their_declared_class_across_source_files() {
        let member = |owner: &str| {
            let mut ir = fallback_function("<generated>$entry");
            let owner = krusty::types::type_name(owner);
            ir.classes.push(krusty::ir::IrClass::synthetic(owner));
            ir.functions[0].is_static = false;
            ir.functions[0].dispatch_receiver = Some(owner);
            ir
        };
        let mut first_file = member("sample/First");
        let second_file = member("sample/Second");
        assert!(first_file.classes[0].methods.is_empty());
        assert!(second_file.classes[0].methods.is_empty());
        let first = symbols(&first_file, "shared-module", file(0), HashSet::default());
        let second = symbols(&second_file, "shared-module", file(0), HashSet::default());
        assert_ne!(
            first.functions[0], second.functions[0],
            "generated member names must not collide across files of the same module"
        );
        // Multiple generated entries of the same class still use the shared collision allocator.
        first_file.functions.push(first_file.functions[0].clone());
        let repeated = symbols(&first_file, "shared-module", file(0), HashSet::default());
        assert_ne!(repeated.functions[0], repeated.functions[1]);
    }

    #[test]
    fn top_level_accessors_are_named_by_their_property_across_source_files() {
        let accessor_file = |property: u32| {
            let mut ir = fallback_function("getSize");
            ir.functions.push(ir.functions[0].clone());
            ir.functions[1].name = "setSize".to_string();
            ir.local_property_layouts.insert(
                krusty::fir::PropertyId::from_raw(property),
                krusty::ir::IrLocalPropertyLayout::TopLevelAccessor {
                    getter: 0,
                    setter: Some(1),
                    receiver: Some(Ty::Int),
                    context_parameters: Vec::new(),
                    delegate: None,
                },
            );
            ir
        };
        let first = symbols(
            &accessor_file(3),
            "shared-module",
            file(0),
            HashSet::default(),
        );
        let second = symbols(
            &accessor_file(4),
            "shared-module",
            file(0),
            HashSet::default(),
        );
        assert_eq!(
            first.functions,
            [
                "kt_modprop_getter_shared_2d_module_3",
                "kt_modprop_setter_shared_2d_module_3"
            ]
        );
        assert_eq!(
            second.functions,
            [
                "kt_modprop_getter_shared_2d_module_4",
                "kt_modprop_setter_shared_2d_module_4"
            ]
        );
        assert_eq!(first.cross_file, [false, false]);
    }

    #[test]
    fn fallback_functions_are_namespaced_by_source_module() {
        let first = symbols(
            &fallback_function("local"),
            "first-module",
            file(0),
            HashSet::default(),
        );
        let second = symbols(
            &fallback_function("local"),
            "second-module",
            file(0),
            HashSet::default(),
        );

        assert_eq!(
            first.functions,
            ["kt_modlocal_first_2d_module_0_sample_local"]
        );
        assert_eq!(
            second.functions,
            ["kt_modlocal_second_2d_module_0_sample_local"]
        );
    }

    #[test]
    fn local_functions_of_one_module_are_named_by_their_source_file() {
        // An inline function's lambda and its expansion in a caller's file carry one name.
        let lambda = fallback_function("baz$fir$2$0$3");
        let declaring = symbols(&lambda, "shared-module", file(0), HashSet::default());
        let expanded = symbols(&lambda, "shared-module", file(1), HashSet::default());
        assert_ne!(declaring.functions, expanded.functions);
    }
}
