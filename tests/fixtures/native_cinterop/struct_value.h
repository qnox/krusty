/* One struct of each System V x86-64 class a C call passes by value. */
typedef struct { double x; double y; } SvPair;           /* SSE, SSE */
typedef struct { long a; double b; } SvMixed;            /* INTEGER, SSE */
typedef struct { float x; float y; float z; } SvFloats;  /* SSE, SSE (12 bytes) */
typedef struct { long a; long b; long c; } SvBig;        /* memory (24 bytes) */

SvPair sv_make_pair(double x, double y);
double sv_pair_sum(SvPair pair);
SvMixed sv_make_mixed(long a, double b);
double sv_mixed_sum(SvMixed mixed);
SvFloats sv_make_floats(float x, float y, float z);
float sv_floats_sum(SvFloats floats);
SvBig sv_make_big(long a, long b, long c);
long sv_big_sum(long scale, SvBig big, long offset);

/* The same functions behind pointers, which Kotlin calls through `invoke`. */
typedef double (*SvPairSumFn)(SvPair pair);
typedef SvMixed (*SvMixedMakeFn)(long a, double b);
typedef long (*SvBigSumFn)(long scale, SvBig big, long offset);
SvPairSumFn sv_pair_sum_pointer(void);
SvMixedMakeFn sv_make_mixed_pointer(void);
SvBigSumFn sv_big_sum_pointer(void);
