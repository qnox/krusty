typedef int (*rv_visit_t)(const char *data, int count);
int rv_visit(const char *data, int count, rv_visit_t visit);
