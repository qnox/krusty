#include <base.h>
struct dep_box { struct base_point corner; base_id id; enum base_color color; };
base_id dep_next(base_id id, struct base_point *at, enum base_color color);
base_point_t dep_origin(void);
