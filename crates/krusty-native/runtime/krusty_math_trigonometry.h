/* The number format and tables shared by the files `krusty_math_trigonometry*.c`, from
 * CORE-MATH's correctly rounded `sin`, `cos` and `tan` (https://core-math.gitlabpages.inria.fr), as
 * the `core-math-sys` crate 1.4.0 carries them.
 *
 * Copyright (c) 2022-2025 Paul Zimmermann and Tom Hubrecht. SPDX-License-Identifier: MIT */
#ifndef KRUSTY_MATH_TRIGONOMETRY_H
#define KRUSTY_MATH_TRIGONOMETRY_H

#include "krusty_math.h"

typedef unsigned __int128 u128;

/* The number (-1)^sgn*(hi/2^64+lo/2^128)*2^ex. Every target of this runtime is little-endian. */
typedef union {
  struct {
    u128 r;
    int64_t _ex;
    uint64_t _sgn;
  };
  struct {
    uint64_t lo;
    uint64_t hi;
    int64_t ex;
    uint64_t sgn;
  };
} dint64_t;

extern const uint64_t krusty_trigonometry_T[20];
extern const dint64_t krusty_trigonometry_S[256];
extern const dint64_t krusty_trigonometry_C[256];
extern const double krusty_trigonometry_SC[256][3];
extern const uint64_t krusty_trigonometry_Tinv[256];

#define T krusty_trigonometry_T
#define S krusty_trigonometry_S
#define C krusty_trigonometry_C
#define SC krusty_trigonometry_SC
#define Tinv krusty_trigonometry_Tinv

#endif
