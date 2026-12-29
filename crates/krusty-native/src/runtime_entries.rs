//! Which runtime functions touch shared runtime state, derived from the compiled objects and the
//! global table (`runtime/state.tsv`), so that a runtime function added later cannot be forgotten.
//!
//! `runtime/entries.tsv` lists every function the runtime exports that reaches state tagged `lock`
//! or `world-stopped` (`docs/NATIVE.md`, "Runtime state and threads"), directly or through the
//! functions it calls:
//!
//! - `yields`: it can hand the mutator lock to another thread: it reaches `kt_mutator_lock`, or it
//!   reaches shared state and also calls through a function pointer, which is how the runtime
//!   calls back into compiled code (a comparator, `equals`, `toString`, a `forEach` lambda), and
//!   that code polls for safepoints. A thread inside one is not running Kotlin, and holds no
//!   runtime lock across it.
//! - `allocates`: it reaches shared state only by allocating (`kt_gc_allocate`, itself listed). The
//!   allocator takes chunks no other thread allocates from, and the heap lock only to lease a new
//!   one, so these entries run in parallel without the runtime lock.
//! - `locked`: it reads or writes shared state and never hands the mutator lock over. A program
//!   whose threads run in parallel (`-Xnative-parallel`) takes the runtime lock around it.
//!
//! A function in neither group touches only its arguments, thread-local state, atomics or state
//! set once at start. Calls through a function pointer are found in the disassembly of the
//! x86-64 objects (`objdump`): every function containing one, which includes the jump of a `switch`
//! table, is treated as calling back, so the table errs towards `yields`. The other architectures
//! compile the same sources.

use std::collections::{BTreeMap, BTreeSet};

use object::{
    BinaryFormat, Object as _, ObjectSection as _, ObjectSymbol as _, RelocationTarget,
    SectionKind, SymbolKind,
};

use crate::runtime_objects;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EntryKind {
    Locked,
    Yields,
    Allocates,
}

impl EntryKind {
    fn name(self) -> &'static str {
        match self {
            EntryKind::Locked => "locked",
            EntryKind::Yields => "yields",
            EntryKind::Allocates => "allocates",
        }
    }
}

/// The global functions of the Linux runtime objects and what each reaches, with the tag of every
/// variable named in `state.tsv`.
fn derived() -> BTreeMap<String, EntryKind> {
    let mut tags: BTreeMap<String, String> = BTreeMap::new();
    for line in include_str!("../runtime/state.tsv").lines() {
        let columns: Vec<&str> = line.split('\t').collect();
        if columns.len() == 4 {
            tags.insert(columns[1].to_string(), columns[2].to_string());
        }
    }
    let shared = |node: &str| {
        let name = node.rsplit(':').next().unwrap_or(node);
        let name = match name.rsplit_once('.') {
            Some((owner, digits)) if digits.bytes().all(|byte| byte.is_ascii_digit()) => owner,
            _ => name,
        };
        matches!(
            tags.get(name).map(String::as_str),
            Some("lock" | "world-stopped")
        )
    };
    let (mut edges, globals) = call_graph();
    // Only a thread in a window takes this path, and it takes the lock there itself, so it says
    // nothing about what a call of an allocating function does to a thread that holds the lock.
    for targets in edges.values_mut() {
        targets.retain(|target| !target.ends_with(WINDOW_ALLOCATOR));
    }
    // The allocator is a boundary: reaching it is `allocates`, not a use of the state behind it.
    let reach = |seed: &dyn Fn(&str) -> bool, through_allocator: bool| {
        let mut reached = BTreeSet::new();
        loop {
            let before = reached.len();
            for (function, targets) in &edges {
                if !reached.contains(function)
                    && targets.iter().any(|target| {
                        (through_allocator || target != ALLOCATOR)
                            && (reached.contains(target) || seed(target))
                    })
                {
                    reached.insert(function.clone());
                }
            }
            if reached.len() == before {
                return reached;
            }
        }
    };
    let callers = indirect_callers();
    let yields = reach(&|node| node.ends_with("kt_mutator_lock"), true);
    let calls_back: BTreeSet<String> = reach(&|node| callers.contains(node), false)
        .into_iter()
        .chain(callers.iter().cloned())
        .collect();
    let touches = reach(&shared, false);
    let allocates = reach(&|node| node == ALLOCATOR, true);
    globals
        .into_iter()
        .filter_map(|function| {
            let kind = if yields.contains(&function) {
                EntryKind::Yields
            } else if touches.contains(&function) && function != ALLOCATOR {
                if calls_back.contains(&function) {
                    EntryKind::Yields
                } else {
                    EntryKind::Locked
                }
            } else if allocates.contains(&function) || function == ALLOCATOR {
                EntryKind::Allocates
            } else {
                return None;
            };
            Some((function, kind))
        })
        .collect()
}

/// The functions of the x86-64 Linux objects that call or jump through a register or memory
/// operand, named as [`node`] names them.
fn indirect_callers() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let target = crate::NativeTarget::new(crate::Arch::X86_64, crate::Os::Linux);
    let Some(objects) = runtime_objects(target) else {
        return found;
    };
    for (file, bytes) in objects {
        let parsed = object::File::parse(*bytes).expect("a runtime object parses");
        if parsed.format() != BinaryFormat::Elf {
            continue;
        }
        let globals: BTreeSet<String> = parsed
            .symbols()
            .filter(|symbol| symbol.is_global() && !symbol.is_undefined())
            .filter_map(|symbol| symbol.name().ok().map(str::to_string))
            .collect();
        let scratch = std::env::temp_dir().join(format!(
            "krusty-entries-{}-{}",
            std::process::id(),
            file.replace('/', "_")
        ));
        std::fs::write(&scratch, bytes).expect("write a runtime object");
        let listing = ["objdump", "llvm-objdump"]
            .iter()
            .find_map(|tool| {
                std::process::Command::new(tool)
                    .args(["-d", "--no-show-raw-insn"])
                    .arg(&scratch)
                    .output()
                    .ok()
                    .filter(|output| output.status.success())
            })
            .expect(
                "objdump or llvm-objdump is needed to find the runtime's calls through pointers",
            );
        let _ = std::fs::remove_file(&scratch);
        let mut current: Option<String> = None;
        for line in String::from_utf8_lossy(&listing.stdout).lines() {
            if let Some(header) = line.strip_suffix(">:") {
                current = header.split_once(" <").map(|(_, name)| name.to_string());
            } else if let Some(function) = &current {
                let mut parts = line.split_whitespace().skip(1);
                let indirect = std::iter::from_fn(|| parts.next())
                    .skip_while(|word| !matches!(*word, "call" | "callq" | "jmp" | "jmpq"))
                    .nth(1)
                    .is_some_and(|operand| operand.starts_with('*'));
                if indirect {
                    found.insert(node(file, function, globals.contains(function)));
                }
            }
        }
    }
    found
}

/// The one entry that allocates.
const ALLOCATOR: &str = "kt_gc_allocate";

/// The bound of the calling thread's stack walk. It reads the holder's record only for a caller
/// that is not in a window.
const CALLER_STACK_BOTTOM: &str = "kt_threads_running_bottom";

/// The allocator's path for a thread in a window.
const WINDOW_ALLOCATOR: &str = ":kt_gc_allocate_from_window";

/// The functions of the runtime objects a data section points to: the methods of the runtime's
/// dispatch tables, which compiled code calls without naming them.
fn table_targets() -> BTreeSet<String> {
    let mut targets = BTreeSet::new();
    for target in crate::NativeTarget::ALL {
        let Some(objects) = runtime_objects(*target) else {
            continue;
        };
        for (file, bytes) in objects {
            let parsed = object::File::parse(*bytes).expect("a runtime object parses");
            if parsed.format() != BinaryFormat::Elf {
                continue;
            }
            for section in parsed.sections() {
                if section.kind() == SectionKind::Text {
                    continue;
                }
                for (_, relocation) in section.relocations() {
                    let RelocationTarget::Symbol(index) = relocation.target() else {
                        continue;
                    };
                    let symbol = parsed.symbol_by_index(index).expect("a relocation symbol");
                    let symbol = if symbol.kind() == SymbolKind::Section {
                        let start = relocation.addend() as u64;
                        parsed.symbols().find(|candidate| {
                            candidate.section_index() == symbol.section_index()
                                && candidate.kind() == SymbolKind::Text
                                && candidate.address() == start
                        })
                    } else {
                        Some(symbol)
                    };
                    let Some(symbol) = symbol else {
                        continue;
                    };
                    let name = symbol.name().expect("a symbol name");
                    let global = symbol.is_global() || symbol.is_undefined();
                    if symbol.kind() == SymbolKind::Text || symbol.is_undefined() {
                        targets.insert(node(file, name, global));
                    }
                }
            }
        }
    }
    targets
}

/// A dispatch table's method is called with no bracket around it, from a thread that may be in a
/// window. It may allocate, since the allocator takes the lock itself there; any other shared
/// state it reached would be touched without the lock.
#[test]
fn a_runtime_table_method_reaches_shared_state_only_through_the_allocator() {
    if !crate::prebuilt_available() {
        return;
    }
    let targets = table_targets();
    assert!(
        targets
            .iter()
            .any(|target| target.ends_with("kt_map_equals")),
        "the tables' methods were not found: {targets:?}"
    );
    let (mut edges, _) = call_graph();
    let tags: BTreeSet<&str> = include_str!("../runtime/state.tsv")
        .lines()
        .filter_map(|line| {
            let mut columns = line.split('\t').skip(1);
            let name = columns.next()?;
            (columns.next() == Some("lock")).then_some(name)
        })
        .collect();
    for reached in edges.values_mut() {
        reached.retain(|target| target != ALLOCATOR && target != CALLER_STACK_BOTTOM);
    }
    let mut unsafe_methods = Vec::new();
    for method in &targets {
        let mut seen = BTreeSet::new();
        let mut pending = vec![method.clone()];
        while let Some(function) = pending.pop() {
            if !seen.insert(function.clone()) {
                continue;
            }
            for target in edges.get(&function).into_iter().flatten() {
                let name = target.rsplit(':').next().unwrap_or(target);
                if tags.contains(name) {
                    unsafe_methods.push(format!("{method} reaches {name}"));
                } else {
                    pending.push(target.clone());
                }
            }
        }
    }
    assert!(unsafe_methods.is_empty(), "{unsafe_methods:#?}");
}

/// A function is named by its symbol when global and `object:symbol` when local to its object.
fn node(object: &str, name: &str, global: bool) -> String {
    if global {
        name.to_string()
    } else {
        format!("{object}:{name}")
    }
}

/// What each function of the ELF runtime objects references, and which of them are global. Every
/// function has its own section (`-ffunction-sections`) and every variable too
/// (`-fdata-sections`), so a relocation against a section names one function or variable.
fn call_graph() -> (BTreeMap<String, BTreeSet<String>>, BTreeSet<String>) {
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut globals = BTreeSet::new();
    for target in crate::NativeTarget::ALL {
        let Some(objects) = runtime_objects(*target) else {
            continue;
        };
        for (file, bytes) in objects {
            let parsed = object::File::parse(*bytes).expect("a runtime object parses");
            if parsed.format() != BinaryFormat::Elf {
                continue;
            }
            let mut owner: BTreeMap<usize, (String, bool)> = BTreeMap::new();
            for symbol in parsed.symbols() {
                let Some(section) = symbol.section_index() else {
                    continue;
                };
                let name = symbol.name().expect("a symbol name");
                if symbol.is_undefined()
                    || matches!(symbol.kind(), SymbolKind::Section | SymbolKind::File)
                    || name.is_empty()
                    || name.starts_with('$')
                    || name.starts_with(".L")
                {
                    continue;
                }
                if symbol.kind() == SymbolKind::Text && symbol.is_global() {
                    globals.insert(name.to_string());
                }
                owner
                    .entry(section.0)
                    .or_insert((name.to_string(), symbol.is_global()));
            }
            // Hand-written assembly puts several functions in one section, so a relocation belongs
            // to the last function that starts at or before it, not to the section's first.
            let mut starts: BTreeMap<usize, Vec<(u64, String, bool)>> = BTreeMap::new();
            for symbol in parsed.symbols() {
                let (Some(section), SymbolKind::Text, false) =
                    (symbol.section_index(), symbol.kind(), symbol.is_undefined())
                else {
                    continue;
                };
                let name = symbol.name().expect("a symbol name");
                if !name.is_empty() && !name.starts_with('$') && !name.starts_with(".L") {
                    starts.entry(section.0).or_default().push((
                        symbol.address(),
                        name.to_string(),
                        symbol.is_global(),
                    ));
                }
            }
            for functions in starts.values_mut() {
                functions.sort();
            }
            for section in parsed.sections() {
                if section.kind() != SectionKind::Text {
                    continue;
                }
                let Some(functions) = starts.get(&section.index().0) else {
                    continue;
                };
                for (offset, relocation) in section.relocations() {
                    let Some((_, caller, caller_global)) = functions
                        .iter()
                        .rev()
                        .find(|(start, _, _)| *start <= offset)
                    else {
                        continue;
                    };
                    let caller = node(file, caller, *caller_global);
                    let RelocationTarget::Symbol(index) = relocation.target() else {
                        continue;
                    };
                    let target = parsed.symbol_by_index(index).expect("a relocation symbol");
                    let named = if target.kind() == SymbolKind::Section {
                        target
                            .section_index()
                            .and_then(|section| owner.get(&section.0))
                            .map(|(name, global)| (name.clone(), *global))
                    } else {
                        let name = target.name().expect("a symbol name").to_string();
                        Some((name, target.is_global() || target.is_undefined()))
                    };
                    if let Some((name, global)) = named {
                        edges
                            .entry(caller)
                            .or_default()
                            .insert(node(file, &name, global));
                    }
                }
            }
        }
    }
    (edges, globals)
}

fn listed() -> BTreeMap<String, EntryKind> {
    let mut rows = BTreeMap::new();
    for line in include_str!("../runtime/entries.tsv").lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (symbol, kind) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("entries.tsv row needs `symbol<TAB>kind`: {line}"));
        let kind = match kind {
            "locked" => EntryKind::Locked,
            "yields" => EntryKind::Yields,
            "allocates" => EntryKind::Allocates,
            other => panic!("entries.tsv row `{line}` names the kind `{other}`"),
        };
        assert!(
            rows.insert(symbol.to_string(), kind).is_none(),
            "entries.tsv names `{symbol}` twice"
        );
    }
    rows
}

#[test]
fn every_runtime_entry_that_touches_shared_state_is_classified() {
    if !crate::prebuilt_available() {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI must build the native runtime, but krusty was built without a C compiler for it"
        );
        return;
    }
    let derived = derived();
    let table = listed();
    let render = |rows: Vec<(&String, &EntryKind)>| {
        rows.into_iter()
            .map(|(symbol, kind)| format!("{symbol}\t{}", kind.name()))
            .collect::<Vec<_>>()
    };
    let missing = render(
        derived
            .iter()
            .filter(|(symbol, kind)| table.get(*symbol) != Some(kind))
            .collect(),
    );
    let stale = render(
        table
            .iter()
            .filter(|(symbol, kind)| derived.get(*symbol) != Some(kind))
            .collect(),
    );
    assert_eq!(
        (missing, stale),
        (Vec::<String>::new(), Vec::<String>::new()),
        "runtime/entries.tsv must list exactly the runtime functions that reach shared state: the \
         first list is rows to add or correct, the second is rows to remove or correct"
    );
}
