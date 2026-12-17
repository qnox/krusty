#ifndef KRUSTY_SHARED_CALL_H
#define KRUSTY_SHARED_CALL_H

int krusty_shared_sum(int left, int right);
long long krusty_shared_scale(long long value, int factor);
/* A variadic function: it declares `vararg` in the interop KLIB and shares the library with callable ones. */
int krusty_shared_total(int count, ...);
double krusty_shared_mean(int count, ...);
/* A fixed floating-point parameter before the variable ones. */
double krusty_shared_scaled(double factor, int count, ...);

#endif
