/* A stand-in for a Kotlin/Native platform library's headers. Kotlin/Native's build of it declares
 * both functions; krusty's replacement is built with KRUSTY_PLATFORM_REPLACEMENT defined, so the
 * second is a declaration only the stock library makes. */
int krusty_standin_sum(int a, int b);
#ifndef KRUSTY_PLATFORM_REPLACEMENT
int krusty_standin_stock_only(void);
#endif
