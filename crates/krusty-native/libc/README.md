# Vendored C library headers

The headers `krusty cinterop` reads for a Linux target, instead of a C library sysroot downloaded
from elsewhere. They are Zig's merged glibc header tree, copied byte for byte from a Zig release
(`lib/libc/include`). Nothing here is edited by hand; `scripts/update-libc-headers.sh <zig-version>`
replaces it and records the release in `SOURCE`.

A target reads these directories, first match wins, the order Zig searches them:

| target | directories |
| --- | --- |
| `linux_x64` | `x86-linux-gnu`, `generic-glibc`, `x86-linux-any`, `any-linux-any` |
| `linux_arm64` | `aarch64-linux-gnu`, `generic-glibc`, `aarch64-linux-any`, `any-linux-any` |

`build.rs` merges each target's directories, then `compat/` last, and embeds them compressed, so a build reads no
sysroot and downloads nothing.

`compat/` holds krusty's own stand-ins for headers a newer glibc dropped but Kotlin/Native's
`posix.def` still names (`xlocale.h`, removed in glibc 2.26).

## Licenses

- `LICENSE.zig`: Zig, MIT. The tree is its work of selecting and merging per-target headers.
- `LICENSES.glibc`: the GNU C Library's copying notices. The glibc headers are LGPL-2.1-or-later
  with the library's exceptions, and each file keeps its own notice.
- `any-linux-any` and the `*-linux-any` directories hold the Linux UAPI headers
  (`GPL-2.0 WITH Linux-syscall-note`, noted in each file), whose syscall note permits use by programs.

krusty reads these files and never links them; an interop library records declarations derived
from them, not their text.
