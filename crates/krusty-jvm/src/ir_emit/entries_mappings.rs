//! The synthetic mapping classes kotlinc gives each class that reads the entries of an enum
//! without a static `getEntries()`: a Java enum, or a Kotlin enum compiled before `entries`
//! existed. `Owner$EntriesMappings` serves the `E.entries` property, and
//! `Owner$EntriesIntrinsicMappings` serves an inlined reified `enumEntries<T>()`.
//!
//! A class holds one `EnumEntries` per such enum, numbered `entries$N` in the order the owning
//! class first reads one, each built in `<clinit>` from the enum's `values()`
//! (`EnumEntriesKt.enumEntries(E[])`). Which class reads the entries is a placement fact of this
//! backend, so the fields are claimed as code is emitted.

use super::static_accessors::EmissionContext;
use super::*;
use krusty::jvm::classfile::InnerClassSpec;
use krusty::jvm::reified_arguments::{EnumEntriesRead, EnumEntriesReads, EnumEntriesSource};

/// Which read a mapping class serves. kotlinc keeps a separate class for each.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MappingKind {
    /// An `E.entries` property read.
    Property,
    /// An inlined reified `enumEntries<T>()`.
    Intrinsic,
}

impl MappingKind {
    fn class_name(self) -> &'static str {
        match self {
            MappingKind::Property => "EntriesMappings",
            MappingKind::Intrinsic => "EntriesIntrinsicMappings",
        }
    }
}

const ENUM_ENTRIES: &str = "kotlin/enums/EnumEntries";
/// `PUBLIC | STATIC | FINAL | SYNTHETIC`, as both sides of the nesting declare it.
const INNER_CLASS_ACCESS: u16 = 0x1019;

/// The mapped enums of every class this emission run wrote code for, in first-read order.
#[derive(Default)]
pub(super) struct EntriesMappingTables {
    owners: Vec<(String, MappingKind, Vec<String>)>,
}

impl EntriesMappingTables {
    pub(super) fn clear(&mut self) {
        self.owners.clear();
    }

    /// The field index `owner` reads `enum_class`'s entries from, assigned on first claim.
    fn claim(&mut self, owner: &str, kind: MappingKind, enum_class: &str) -> usize {
        let Some(at) = self
            .owners
            .iter()
            .position(|(name, claimed, _)| name == owner && *claimed == kind)
        else {
            self.owners
                .push((owner.to_string(), kind, vec![enum_class.to_string()]));
            return 0;
        };
        let enums = &mut self.owners[at].2;
        if let Some(index) = enums.iter().position(|claimed| claimed == enum_class) {
            return index;
        }
        enums.push(enum_class.to_string());
        enums.len() - 1
    }

    /// The `InnerClasses` rows an owning class declares for its mappings, once it has any.
    pub(super) fn inner_classes(&self, owner: &str) -> Vec<InnerClassSpec> {
        self.owners
            .iter()
            .filter(|(name, _, _)| name == owner)
            .map(|(_, kind, _)| inner_class_spec(owner, *kind))
            .collect()
    }

    /// Write the mapping class of every owner, in first-claim order.
    pub(super) fn write_classes(
        &self,
        env: &EmitEnv,
        opts: &EmitOptions,
    ) -> Vec<(String, Vec<u8>)> {
        self.owners
            .iter()
            .map(|(owner, kind, enums)| {
                let internal = mappings_class(owner, *kind);
                let bytes = write_class(owner, *kind, &internal, enums, env, opts);
                (internal, bytes)
            })
            .collect()
    }
}

fn mappings_class(owner: &str, kind: MappingKind) -> String {
    format!("{owner}${}", kind.class_name())
}

fn entries_field(index: usize) -> String {
    format!("entries${index}")
}

fn inner_class_spec(owner: &str, kind: MappingKind) -> InnerClassSpec {
    InnerClassSpec {
        inner: mappings_class(owner, kind),
        outer: Some(owner.to_string()),
        name: Some(kind.class_name().to_string()),
        access: INNER_CLASS_ACCESS,
    }
}

/// `final class Owner$EntriesMappings` (or `$EntriesIntrinsicMappings`) with one `public static final synthetic
/// EnumEntries<E> entries$N` per enum, each initialized in `<clinit>` as kotlinc's field
/// initializer does: `EnumEntriesKt.enumEntries((Enum[]) E.values())`.
fn write_class(
    owner: &str,
    kind: MappingKind,
    internal: &str,
    enums: &[String],
    env: &EmitEnv,
    opts: &EmitOptions,
) -> Vec<u8> {
    let mut cw = new_registered_writer(env, internal, "java/lang/Object", opts);
    cw.set_access(0x1031); // PUBLIC | FINAL | SUPER | SYNTHETIC
    cw.reserve_method_name("<clinit>");
    cw.reserve_descriptor("()V");
    let mut code = CodeBuilder::new(0);
    for (index, enum_class) in enums.iter().enumerate() {
        let values = cw.methodref(enum_class, "values", &format!("()[L{enum_class};"));
        code.invokestatic(values, 0, 1);
        let array = cw.class_ref("[Ljava/lang/Enum;");
        code.checkcast(array);
        let entries = cw.methodref(
            "kotlin/enums/EnumEntriesKt",
            "enumEntries",
            &format!("([Ljava/lang/Enum;)L{ENUM_ENTRIES};"),
        );
        code.invokestatic(entries, 1, 1);
        let field = cw.fieldref(
            internal,
            &entries_field(index),
            &format!("L{ENUM_ENTRIES};"),
        );
        code.putstatic(field, 1);
    }
    code.ret_void();
    code.link();
    cw.add_method(0x0008, "<clinit>", "()V", &code); // STATIC
    for (index, enum_class) in enums.iter().enumerate() {
        let signature = format!("L{ENUM_ENTRIES}<L{enum_class};>;");
        cw.add_field_sig(
            0x1019, // PUBLIC | STATIC | FINAL | SYNTHETIC
            &entries_field(index),
            &format!("L{ENUM_ENTRIES};"),
            Some(&signature),
        );
    }
    // The owner may itself be nested (an object expression), which the file's nest declares.
    cw.add_inner_class(inner_class_spec(owner, kind));
    metadata_policy::finish_public_synthetic_class(cw, env)
}

/// Seed every class's synthetic mapping tables (`$WhenMappings`, `$EntriesMappings`, and
/// `$EntriesIntrinsicMappings`) in source order before emission.
pub(super) fn seed_class_mappings(
    ir: &IrFile,
    facade: &str,
    contexts: &[EmissionContext],
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    run: &EmitRun,
) {
    super::when_mappings::seed(ir, facade, contexts, run);
    seed(ir, facade, contexts, classifiers, run);
}

/// Number the `$EntriesMappings` fields of every class of this pass from the `entries` reads its
/// code holds, ordered by where each read stands in the source: kotlinc claims them as it visits
/// the class's declarations, lambdas in place, before any code is generated. Emission only reads
/// these numbers, so a lifted lambda emitted after its siblings keeps the number its source
/// position gives it. A read of an enum that publishes an accessor claims nothing.
pub(super) fn seed(
    ir: &IrFile,
    facade: &str,
    contexts: &[EmissionContext],
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    run: &EmitRun,
) {
    let roots = match super::when_mappings::code_roots(ir, contexts) {
        Ok(roots) => roots,
        Err(reason) => {
            run.set_emit_error(reason);
            return;
        }
    };
    for (context, roots) in contexts.iter().zip(roots) {
        let mut reads = Vec::new();
        for (root, _) in roots {
            collect_reads(ir, root, &mut reads);
        }
        if reads.is_empty() {
            continue;
        }
        reads.sort_by_key(|&(line, expression, _)| (line, expression));
        let owner = context.owner.internal_name(facade);
        for (_, _, classifier) in reads {
            let Some(declaration) = classifiers.classifier(classifier) else {
                continue;
            };
            if declaration.kind != krusty::libraries::TypeKind::Enum
                || declaration.enum_entries_accessor.is_some()
            {
                continue;
            }
            let internal = krusty::jvm::names::owned_classfile_internal_name(classifier);
            run.entries_mappings
                .borrow_mut()
                .claim(&owner, MappingKind::Property, &internal);
        }
    }
}

/// Every `E.entries` read under `root`, each once, with its source line and expression id.
fn collect_reads(
    ir: &IrFile,
    root: ExprId,
    reads: &mut Vec<(u32, ExprId, krusty::types::TypeName)>,
) {
    let mut seen = krusty::fx_hash::HashSet::default();
    let mut pending = vec![root];
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::EnumEntries { classifier } = ir.expr(expression) {
            let line = ir.start_line(expression).unwrap_or(u32::MAX);
            reads.push((line, expression, *classifier));
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
}

/// How one inline call of the class `owner` reads an enum's entries: through the static accessor
/// the enum's declaration publishes ([`EnumEntriesAccessor`](krusty::backend::EnumEntriesAccessor),
/// which every provider normalizes the same way), otherwise through `owner`'s mapping class. The
/// declaration is found by the argument's semantic identity, never by its JVM spelling.
pub(super) struct CallEnumEntries<'e> {
    pub(super) classifiers: &'e dyn krusty::backend::BackendClassifierSource,
    pub(super) run: &'e EmitRun,
    pub(super) owner: &'e str,
}

impl EnumEntriesReads for CallEnumEntries<'_> {
    fn entries(
        &mut self,
        classifier: krusty::types::TypeName,
        internal: &str,
    ) -> Option<EnumEntriesRead> {
        self.entries_read(classifier, internal)
    }
}

impl EnumEntriesSource for CallEnumEntries<'_> {
    fn entries_read(
        &self,
        classifier: krusty::types::TypeName,
        internal: &str,
    ) -> Option<EnumEntriesRead> {
        let declaration = self.classifiers.classifier(classifier)?;
        if declaration.kind != krusty::libraries::TypeKind::Enum {
            return None;
        }
        if let Some(accessor) = &declaration.enum_entries_accessor {
            return Some(accessor_call(accessor));
        }
        let index = self.run.entries_mappings.borrow_mut().claim(
            self.owner,
            MappingKind::Intrinsic,
            internal,
        );
        Some(EnumEntriesRead::Mapping {
            class: mappings_class(self.owner, MappingKind::Intrinsic),
            field: entries_field(index),
        })
    }
}

/// How the class `owner` reads the `entries` property of an enum: through the static accessor the
/// enum's declaration publishes, otherwise through `owner`'s `$EntriesMappings` class.
pub(super) fn property_entries_read(
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    run: &EmitRun,
    owner: &str,
    classifier: krusty::types::TypeName,
    internal: &str,
) -> Option<EnumEntriesRead> {
    let declaration = classifiers.classifier(classifier)?;
    if declaration.kind != krusty::libraries::TypeKind::Enum {
        return None;
    }
    if let Some(accessor) = &declaration.enum_entries_accessor {
        return Some(accessor_call(accessor));
    }
    let index = run
        .entries_mappings
        .borrow_mut()
        .claim(owner, MappingKind::Property, internal);
    Some(EnumEntriesRead::Mapping {
        class: mappings_class(owner, MappingKind::Property),
        field: entries_field(index),
    })
}

/// The static call of a published entries accessor. Its owner is a semantic classifier identity
/// (`pkg/Outer.Inner` for a nested enum), so the instruction names the JVM binary class
/// (`pkg/Outer$Inner`) the classfile boundary spells for it.
fn accessor_call(accessor: &krusty::backend::EnumEntriesAccessor) -> EnumEntriesRead {
    EnumEntriesRead::Accessor {
        owner: krusty::jvm::names::owned_classfile_internal_name(accessor.owner),
        name: accessor.name.to_string(),
        descriptor: accessor.descriptor.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_enum_s_accessor_is_called_on_its_jvm_binary_class() {
        let accessor = krusty::backend::EnumEntriesAccessor {
            owner: krusty::types::type_name("entries_probe/Outer.Inner"),
            name: "getEntries".into(),
            descriptor: "()Lkotlin/enums/EnumEntries;".into(),
        };
        assert_eq!(
            accessor_call(&accessor),
            EnumEntriesRead::Accessor {
                owner: "entries_probe/Outer$Inner".to_owned(),
                name: "getEntries".to_owned(),
                descriptor: "()Lkotlin/enums/EnumEntries;".to_owned(),
            }
        );
    }
}
