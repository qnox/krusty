struct S { int a; };
extern long S;
struct F { int mask; };
extern const struct F F[];
enum E { EA };
extern int E;
union U { int a; };
extern int U;
struct fwd;
extern int fwd;
extern int dropped_var;
extern int kept_var;
int dropped_function(int);
int kept_function(int);
#define DROPPED_MACRO 5
#define KEPT_MACRO 6
#define S 7
