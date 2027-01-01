# Third-party notices

krusty is licensed under the Apache License 2.0 (`LICENSE`). It contains, or its releases
redistribute, the work of others listed here, each under the terms reproduced below. The license
texts are copied from the upstream projects. This file ships with every release archive and plugin
package. A program built with krusty Native links the C runtime in `crates/krusty-native/runtime`,
so the notices marked "in built Native programs" also apply to what you distribute from such a
program: pass them on with it.

The Rust crates a release binary links are not listed here. Each compiler and language server
archive carries `THIRD_PARTY_DEPENDENCY_NOTICES.md`, which `scripts/dependency-notices.py` writes
for that binary and target when the archive is packaged. The website serves three fonts under the
SIL Open Font License 1.1 and publishes their licenses at `/font-licenses.txt`.

`scripts/check-third-party-notices.py` (run by CI) fails when a source file carries an outside
copyright or SPDX line, or a `Third-party:` marker, and its path is missing from this file.

| Component | Where | License | In built Native programs |
|---|---|---|---|
| Arm optimized-routines `exp`, `expf`, `log`, `logf`, `log2`, `log2f`, `pow`, `powf` and their tables, taken from musl 1.2.5 | `crates/krusty-native/runtime/krusty_math_{exp,expf,log,logf,log2,pow,powf,data}.c`, `crates/krusty-native/runtime/krusty_math.h` | MIT (Arm), MIT (musl) | yes |
| fdlibm `atan`, `atan2` (FreeBSD msun) | `crates/krusty-native/runtime/krusty_math_atan.c` | Sun fdlibm notice | yes |
| fdlibm `log10`, `log1p`, `expm1`, `sinh`, `cosh`, `tanh`, `asinh`, `acosh`, `atanh` (netlib), their float versions (newlib 4.4.0) | `crates/krusty-native/runtime/krusty_math_{log10,log1p,expm1,hyperbolic,inverse_hyperbolic}.c` | Sun fdlibm notice | yes |
| CORE-MATH `sin`, `cos`, `tan`, `asin`, `acos`, taken from the `core-math-sys` crate 1.4.0 | `crates/krusty-native/runtime/krusty_math_{trigonometry,trigonometry_data,asin_acos}.c`, `crates/krusty-native/runtime/krusty_math_trigonometry.h` | MIT | yes |
| Arm optimized-routines `sinf`, `cosf` and fdlibm `tanf`, taken from newlib 4.4.0 | `crates/krusty-native/runtime/krusty_math_trigonometryf.c` | BSD-3-Clause (Arm), Sun fdlibm notice | yes |
| fdlibm `asinf`, `acosf`, `atanf`, `atan2f`, `remainder`, `remainderf`, taken from newlib 4.4.0 | `crates/krusty-native/runtime/krusty_math_{inverse_trigonometryf,exact}.c` | Sun fdlibm notice | yes |
| CORE-MATH `cbrt`, by way of the Rust `libm` crate 0.2.15, and FreeBSD msun `cbrtf`, taken from musl 1.2.5 | `crates/krusty-native/runtime/krusty_math_cbrt.c` | MIT, Sun fdlibm notice, MIT (musl) | yes |
| Kotlin/Native runtime and standard library behaviour: `HashMap`, `HashSet`, collections | `crates/krusty-native/runtime/krusty_maps.c`, `krusty_collections.c` | Apache 2.0 | yes |
| ASM (`org.objectweb.asm`): `Frame`, `Interpreter`, `InsnList`, `LocalVariablesSorter` | `src/jvm/bytecode_passes/analysis/frame.rs`, `src/jvm/bytecode_passes/insn_list.rs`, `src/jvm/inliner/local_sorter.rs` | BSD-3-Clause | no |
| Kotlin compiler (kotlinc) ports and mirrors | `src/jvm/jvm_class_map.rs`, `src/jvm/method_node.rs`, `src/jvm/bytecode_passes/**`, `src/jvm/inliner/**`, `crates/krusty-jvm/src/ir_emit/frame_map.rs` | Apache 2.0 | no |
| Kotlin/Native platform definitions (`.def` files of `posix`, `iconv`, `linux`), from which `scripts/platform-libraries.sh` builds the platform-library klibs that ship in the compiler archives | `scripts/platform-libraries.sh` | Apache 2.0 | yes |
| Kotlin/Wasm standard library `Double.toString` and `Float.toString` (`Number2String.kt`), based on AssemblyScript's `util/number.ts` | `crates/krusty-wasm/src/runtime/floating_strings.rs` | Apache 2.0 (Kotlin), Apache 2.0 (AssemblyScript) | no; emitted into Wasm modules built for Kotlin releases before 2.5 |
| CityHash64 1.1, as the Kotlin compiler's `CityHash.kt` carries it | `src/metadata/id_signature/city_hash.rs` | MIT (Google), Apache 2.0 (Kotlin) | no |
| LLVM compiler headers | `crates/krusty-native/src/cinterop/include/` | Apache 2.0 with LLVM Exceptions | no |
| Unicode character data (Unicode 15.1.0) | `crates/krusty-native/runtime/krusty_regex_decomposition_data.c` | Unicode License v3 | yes |

## Arm optimized-routines (MIT)

The routines are copies of the ones in musl, which takes them from Arm's optimized-routines
(Szabolcs Nagy). Each file keeps its own Arm copyright line (2017-2018 or 2018). Upstream license
text, from https://github.com/ARM-software/optimized-routines/blob/master/LICENSE:

```

Copyright (c) 1999-2022, Arm Limited.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## musl (MIT)

The Arm routines above were taken from musl 1.2.5 (https://musl.libc.org), whose license is:

```
Copyright © 2005-2020 Rich Felker, et al.

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
----------------------------------------------------------------------

Authors/contributors include:

A. Wilcox
Ada Worcester
Alex Dowad
Alex Suykov
Alexander Monakov
Andre McCurdy
Andrew Kelley
Anthony G. Basile
Aric Belsito
Arvid Picciani
Bartosz Brachaczek
Benjamin Peterson
Bobby Bingham
Boris Brezillon
Brent Cook
Chris Spiegel
Clément Vasseur
Daniel Micay
Daniel Sabogal
Daurnimator
David Carlier
David Edelsohn
Denys Vlasenko
Dmitry Ivanov
Dmitry V. Levin
Drew DeVault
Emil Renner Berthing
Fangrui Song
Felix Fietkau
Felix Janda
Gianluca Anzolin
Hauke Mehrtens
He X
Hiltjo Posthuma
Isaac Dunham
Jaydeep Patil
Jens Gustedt
Jeremy Huntwork
Jo-Philipp Wich
Joakim Sindholt
John Spencer
Julien Ramseier
Justin Cormack
Kaarle Ritvanen
Khem Raj
Kylie McClain
Leah Neukirchen
Luca Barbato
Luka Perkov
M Farkas-Dyck (Strake)
Mahesh Bodapati
Markus Wichmann
Masanori Ogino
Michael Clark
Michael Forney
Mikhail Kremnyov
Natanael Copa
Nicholas J. Kain
orc
Pascal Cuoq
Patrick Oppenlander
Petr Hosek
Petr Skocik
Pierre Carrier
Reini Urban
Rich Felker
Richard Pennington
Ryan Fairfax
Samuel Holland
Segev Finer
Shiz
sin
Solar Designer
Stefan Kristiansson
Stefan O'Rear
Szabolcs Nagy
Timo Teräs
Trutz Behn
Valentin Ochs
Will Dietz
William Haddon
William Pitcock

Portions of this software are derived from third-party works licensed
under terms compatible with the above MIT license:

The TRE regular expression implementation (src/regex/reg* and
src/regex/tre*) is Copyright © 2001-2008 Ville Laurikari and licensed
under a 2-clause BSD license (license text in the source files). The
included version has been heavily modified by Rich Felker in 2012, in
the interests of size, simplicity, and namespace cleanliness.

Much of the math library code (src/math/* and src/complex/*) is
Copyright © 1993,2004 Sun Microsystems or
Copyright © 2003-2011 David Schultz or
Copyright © 2003-2009 Steven G. Kargl or
Copyright © 2003-2009 Bruce D. Evans or
Copyright © 2008 Stephen L. Moshier or
Copyright © 2017-2018 Arm Limited
and labelled as such in comments in the individual source files. All
have been licensed under extremely permissive terms.

The ARM memcpy code (src/string/arm/memcpy.S) is Copyright © 2008
The Android Open Source Project and is licensed under a two-clause BSD
license. It was taken from Bionic libc, used on Android.

The AArch64 memcpy and memset code (src/string/aarch64/*) are
Copyright © 1999-2019, Arm Limited.

The implementation of DES for crypt (src/crypt/crypt_des.c) is
Copyright © 1994 David Burren. It is licensed under a BSD license.

The implementation of blowfish crypt (src/crypt/crypt_blowfish.c) was
originally written by Solar Designer and placed into the public
domain. The code also comes with a fallback permissive license for use
in jurisdictions that may not recognize the public domain.

The smoothsort implementation (src/stdlib/qsort.c) is Copyright © 2011
Valentin Ochs and is licensed under an MIT-style license.

The x86_64 port was written by Nicholas J. Kain and is licensed under
the standard MIT terms.

The mips and microblaze ports were originally written by Richard
Pennington for use in the ellcc project. The original code was adapted
by Rich Felker for build system and code conventions during upstream
integration. It is licensed under the standard MIT terms.

The mips64 port was contributed by Imagination Technologies and is
licensed under the standard MIT terms.

The powerpc port was also originally written by Richard Pennington,
and later supplemented and integrated by John Spencer. It is licensed
under the standard MIT terms.

All other files which have no copyright comments are original works
produced specifically for use as part of this library, written either
by Rich Felker, the main author of the library, or by one or more
contibutors listed above. Details on authorship of individual files
can be found in the git version control history of the project. The
omission of copyright and license comments in each file is in the
interest of source tree size.

In addition, permission is hereby granted for all public header files
(include/* and arch/*/bits/*) and crt files intended to be linked into
applications (crt/*, ldso/dlstart.c, and arch/*/crt_arch.h) to omit
the copyright notice and permission notice otherwise required by the
license, and to use these files without any requirement of
attribution. These files include substantial contributions from:

Bobby Bingham
John Spencer
Nicholas J. Kain
Rich Felker
Richard Pennington
Stefan Kristiansson
Szabolcs Nagy

all of whom have explicitly granted such permission.

This file previously contained text expressing a belief that most of
the files covered by the above exception were sufficiently trivial not
to be subject to copyright, resulting in confusion over whether it
negated the permissions granted in the license. In the spirit of
permissive licensing, and of not having licensing issues being an
obstacle to adoption, that text has been removed.
```

## Arm optimized-routines `sinf` and `cosf` (BSD-3-Clause)

newlib 4.4.0 (https://sourceware.org/newlib) ships these two under this notice, which
`krusty_math_trigonometryf.c` keeps:

```
Copyright (c) 2018 Arm Ltd.  All rights reserved.

SPDX-License-Identifier: BSD-3-Clause

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.
3. The name of the company may not be used to endorse or promote
products derived from this software without specific prior written
permission.

THIS SOFTWARE IS PROVIDED BY ARM LTD ``AS IS'' AND ANY EXPRESS OR IMPLIED
WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
IN NO EVENT SHALL ARM LTD BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## CORE-MATH (MIT)

`cbrt` in `krusty_math_cbrt.c` is a C translation of the Rust port in the `libm` crate 0.2.15
(https://crates.io/crates/libm), whose file names its origin, `core-math/src/binary64/cbrt/cbrt.c`,
and its license, MIT.

`krusty_math_trigonometry.c` and its data and header are CORE-MATH's `sin.c`, `cos.c` and `tan.c`
(Copyright (c) 2022-2025 Paul Zimmermann and Tom Hubrecht), and `krusty_math_asin_acos.c` its `asin.c`
and `acos.c` (Copyright (c) 2022-2026 Alexei Sibidanov), as the `core-math-sys` crate 1.4.0
(https://crates.io/crates/core-math-sys) ships them.

All of them carry the same license text, below each file's own copyright line:

```
Copyright (c) 2021-2022 Alexei Sibidanov.
Ported to Rust in 2025 by Trevor Gross.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## fdlibm (Sun notice)

`krusty_math_atan.c` is FreeBSD's `s_atan.c` and `e_atan2.c`, and `cbrtf` in `krusty_math_cbrt.c` is
its `s_cbrtf.c` (converted to float by Ian Lance Taylor, Cygnus Support; debugged and optimized by
Bruce D. Evans). `krusty_math_log10.c`, `krusty_math_log1p.c`, `krusty_math_expm1.c`,
`krusty_math_hyperbolic.c` and `krusty_math_inverse_hyperbolic.c` are netlib's fdlibm, with the float
versions newlib carries (converted by Ian Lance Taylor, Cygnus Support). `tanf` in
`krusty_math_trigonometryf.c`, `krusty_math_inverse_trigonometryf.c` and `IEEErem` in
`krusty_math_exact.c` are newlib's too. The notice, kept in each
file; some name SunSoft instead of SunPro, and the one of `expm1` is dated 2004 and names neither:

```
====================================================
Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunPro, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.
====================================================
```

## Kotlin and Kotlin/Native (Apache 2.0)

Copyright JetBrains s.r.o. and Kotlin Programming Language contributors. The runtime's `HashMap`
and `HashSet` follow the Kotlin/Native sources `HashMap.kt` and `HashSet.kt` (JetBrains/kotlin
v2.4.10), and the JVM backend's bytecode passes, class mapping and inliner follow kotlinc's own.
The files were rewritten in C and Rust, so they are modified from the originals. The platform-library klibs in the compiler archives are generated from the Kotlin/Native distribution's `.def` files (copyright JetBrains s.r.o.), so they carry declarations derived from them. The Apache License
2.0 is in `LICENSE`.

`floating_strings.rs` writes, as Wasm instructions, the `dtoa` of the Kotlin/Wasm standard library
(`libraries/stdlib/wasm/internal/kotlin/wasm/internal/Number2String.kt`, JetBrains/kotlin v2.4.21),
which is based on the AssemblyScript standard library (`std/assembly/util/number.ts`, copyright
the AssemblyScript authors, Apache License 2.0). `city_hash.rs` follows the compiler's
`CityHash.kt`.

The Kotlin repository carries this NOTICE file (`license/NOTICE.txt`), reproduced as section 4(d)
of the Apache License asks:

```
   =========================================================================
   ==  NOTICE file corresponding to the section 4 d of                    ==
   ==  the Apache License, Version 2.0,                                   ==
   ==  in this case for the Kotlin Compiler distribution.                 ==
   =========================================================================

   Kotlin Compiler
   Copyright 2010-2024 JetBrains s.r.o and respective authors and developers
```

## CityHash (MIT)

```
Copyright (c) 2011 Google, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

## ASM (BSD-3-Clause)

The bytecode analysis in `src/jvm/bytecode_passes/analysis/frame.rs`, the instruction list in
`src/jvm/bytecode_passes/insn_list.rs` and the local-variable sorter in
`src/jvm/inliner/local_sorter.rs` follow ASM's `Frame`, `Interpreter`, `InsnList` and
`LocalVariablesSorter`, translated to Rust. License text from
https://gitlab.ow2.org/asm/asm/-/blob/master/LICENSE.txt:

```

 ASM: a very small and fast Java bytecode manipulation framework
 Copyright (c) 2000-2011 INRIA, France Telecom
 All rights reserved.

 Redistribution and use in source and binary forms, with or without
 modification, are permitted provided that the following conditions
 are met:
 1. Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.
 2. Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in the
    documentation and/or other materials provided with the distribution.
 3. Neither the name of the copyright holders nor the names of its
    contributors may be used to endorse or promote products derived from
    this software without specific prior written permission.

 THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
 AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
 ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
 LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 THE POSSIBILITY OF SUCH DAMAGE.
```

## LLVM (Apache 2.0 with LLVM Exceptions)

The headers in `crates/krusty-native/src/cinterop/include/` are the clang compiler headers. They
are under the Apache License 2.0 (`LICENSE`) with this exception, from
https://github.com/llvm/llvm-project/blob/main/llvm/LICENSE.TXT:

```
---- LLVM Exceptions to the Apache 2.0 License ----

As an exception, if, as a result of your compiling your source code, portions
of this Software are embedded into an Object form of such source code, you
may redistribute such embedded portions in such Object form without complying
with the conditions of Sections 4(a), 4(b) and 4(d) of the License.

In addition, if you combine or link compiled forms of this Software with
software that is licensed under the GPLv2 ("Combined Software") and if a
court of competent jurisdiction determines that the patent provision (Section
3), the indemnity provision (Section 9) or other Section of the License
conflicts with the conditions of the GPLv2, you may retroactively and
prospectively choose to deem waived or otherwise exclude such Section(s) of
the License, but only in their entirety and only with respect to the Combined
Software.
```

## Unicode data (Unicode License v3)

The decomposition tables are generated from Unicode 15.1.0 character data. License text from
https://www.unicode.org/license.txt:

```
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2026 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

## `strerror` messages

The message table in `crates/krusty-native/runtime/krusty_posix_string.c` uses the wording of
glibc's `strerror` ("No such file or directory"), because a program can print these texts and
expects the platform's. Only the short message texts follow glibc; no glibc source code is used.
