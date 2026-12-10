//! The architecture and operating system a native build targets.
//!
//! This exists because cross-compilation is a requirement, not a feature: krusty takes Go's
//! property — every target buildable from any host, with no per-target toolchain — as
//! non-negotiable. Making the target an explicit value rather than "whatever this machine is" is
//! what keeps the host from leaking into the build by default.

mod contract;

pub use contract::{triple, Arch, Os, SUPPORTED};

impl Arch {
    /// The architecture this process is running on, when it is one krusty targets.
    pub fn host() -> Option<Self> {
        Some(match std::env::consts::ARCH {
            "x86_64" => Self::X86_64,
            "aarch64" => Self::Aarch64,
            "riscv64" => Self::Riscv64,
            _ => return None,
        })
    }
}

impl Os {
    pub fn host() -> Option<Self> {
        match std::env::consts::OS {
            "linux" => Some(Self::Linux),
            "windows" => Some(Self::Windows),
            "macos" => Some(Self::MacOs),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NativeTarget {
    pub arch: Arch,
    pub os: Os,
}

impl NativeTarget {
    pub const fn new(arch: Arch, os: Os) -> Self {
        Self { arch, os }
    }

    /// Every target the runtime has a syscall and entry-point implementation for: the build
    /// script's list, which is the one it prebuilds the runtime for.
    pub const ALL: &'static [Self] = &{
        let supported = contract::SUPPORTED;
        let mut all = [Self::new(supported[0].0, supported[0].1); contract::SUPPORTED.len()];
        let mut index = 0;
        while index < supported.len() {
            all[index] = Self::new(supported[index].0, supported[index].1);
            index += 1;
        }
        all
    };

    /// The host, when krusty targets it. `None` is not a failure — it means this machine is not
    /// itself a supported target, which does not stop it from building for ones that are.
    pub fn host() -> Option<Self> {
        let target = Self::new(Arch::host()?, Os::host()?);
        Self::ALL.contains(&target).then_some(target)
    }

    /// The triple passed to the C compiler. The `gnu` component names the ABI, not a libc: the
    /// emitted program is freestanding and links against no C library.
    pub fn triple(self) -> String {
        contract::triple(self.arch, self.os)
    }

    /// The dynamic loader a program that imports from shared libraries names as its interpreter:
    /// the GNU C library's, at the path the psABI supplement of each architecture fixes for it.
    /// A program that imports nothing is static and names none.
    pub fn dynamic_loader(self) -> Option<&'static str> {
        match (self.os, self.arch) {
            (Os::Linux, Arch::X86_64) => Some("/lib64/ld-linux-x86-64.so.2"),
            (Os::Linux, Arch::Aarch64) => Some("/lib/ld-linux-aarch64.so.1"),
            (Os::Linux, Arch::Riscv64) => Some("/lib/ld-linux-riscv64-lp64d.so.1"),
            (Os::Windows | Os::MacOs, _) => None,
        }
    }

    /// The link names (`-l<name>`) of the libraries of the target's C library: those glibc
    /// installs, as the sysroot Kotlin/Native builds for the target holds them (glibc 2.19 for
    /// `linux_x64`). A program does not import one for a library that names it: without another C
    /// library linked, the runtime serves the calls it makes (docs/NATIVE.md, "Go's split").
    pub fn c_library_names(self) -> &'static [&'static str] {
        match self.os {
            Os::Linux => &[
                "BrokenLocale",
                "anl",
                "c",
                "crypt",
                "dl",
                "m",
                "nsl",
                "nss_compat",
                "nss_db",
                "nss_dns",
                "nss_files",
                "nss_hesiod",
                "nss_nis",
                "nss_nisplus",
                "pthread",
                "resolv",
                "rt",
                "thread_db",
                "util",
            ],
            // libSystem is the one library behind the C library, math, threads, `dl` and
            // `resolv` names: Kotlin/Native's macOS `posix.def` asks for `-ldl -lresolv`.
            Os::MacOs => &["System", "c", "dl", "m", "pthread", "resolv"],
            // The runtime stands in for no Windows library: `ws2_32`, which Kotlin/Native's
            // `posix.def` names, is a separate DLL.
            Os::Windows => &[],
        }
    }

    /// The name Kotlin/Native gives this target (`linux_x64`), which its tools take as `-target`
    /// and its libraries are laid out by. `None` for a target Kotlin/Native does not have.
    pub fn konan_name(self) -> Option<&'static str> {
        match (self.os, self.arch) {
            (Os::Linux, Arch::X86_64) => Some("linux_x64"),
            (Os::Linux, Arch::Aarch64) => Some("linux_arm64"),
            (Os::Windows, Arch::X86_64) => Some("mingw_x64"),
            (Os::MacOs, Arch::Aarch64) => Some("macos_arm64"),
            _ => None,
        }
    }

    /// The target Kotlin/Native names `name`, if krusty targets it.
    pub fn from_konan_name(name: &str) -> Option<Self> {
        NativeTarget::ALL
            .iter()
            .copied()
            .find(|target| target.konan_name() == Some(name))
    }

    /// The conventional short name, as a user would write it.
    pub fn name(self) -> String {
        format!("{}-{}", self.os.triple_name(), self.arch.triple_name())
    }
}

impl std::fmt::Display for NativeTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.name())
    }
}

impl std::str::FromStr for NativeTarget {
    type Err = String;

    /// Parses `<os>-<arch>` (`linux-aarch64`), the spelling [`NativeTarget::name`] produces.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        NativeTarget::ALL
            .iter()
            .copied()
            .find(|target| target.name() == text)
            .ok_or_else(|| {
                let supported = NativeTarget::ALL
                    .iter()
                    .map(|target| target.name())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("unknown native target `{text}`; supported: {supported}")
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_round_trips_through_its_name() {
        for target in NativeTarget::ALL {
            assert_eq!(
                target.name().parse::<NativeTarget>().expect("round trip"),
                *target
            );
        }
    }

    #[test]
    fn an_unknown_target_lists_the_supported_ones() {
        let error = "linux-s390x".parse::<NativeTarget>().expect_err("unknown");
        assert_eq!(
            error,
            "unknown native target `linux-s390x`; supported: linux-x86_64, linux-aarch64, \
             linux-riscv64, windows-x86_64, macos-aarch64"
        );
    }

    #[test]
    fn every_supported_architecture_has_a_distinct_elf_machine() {
        // `e_machine` names an instruction set, not an operating system or ABI, so two supported
        // targets that share an architecture share it too. What must hold is that no two
        // ARCHITECTURES do: a shared number would let a test pass while the wrong code was produced.
        let mut architectures: Vec<Arch> =
            NativeTarget::ALL.iter().map(|target| target.arch).collect();
        architectures.sort();
        architectures.dedup();
        let machines = architectures
            .iter()
            .map(|arch| arch.elf_machine())
            .collect::<crate::fx_hash::HashSet<_>>();
        assert_eq!(machines.len(), architectures.len());
    }
}
