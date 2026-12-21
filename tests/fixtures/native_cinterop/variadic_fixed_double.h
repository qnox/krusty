#ifndef KRUSTY_VARIADIC_FIXED_DOUBLE_H
#define KRUSTY_VARIADIC_FIXED_DOUBLE_H

/* A fixed floating-point parameter before floating-point variable ones: System V counts it, too, in
   the vector registers the caller announces in %al. */
double krusty_fixed_double_sum(double base, int count, ...);

#endif
