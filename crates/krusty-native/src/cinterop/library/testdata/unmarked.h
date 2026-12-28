typedef unsigned int flags_t;
struct point { int x; int y; };
enum shade { LIGHT, DARK };
#define LIMIT 10
extern int counter;
int yield_now(void);
unsigned long measure(const char *text);
