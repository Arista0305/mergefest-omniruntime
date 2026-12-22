#include "omnirt.h"

void run(void) {
    static const char greeting[] = "Hello from C!";
    omnirt_log(greeting, sizeof greeting - 1);
}
