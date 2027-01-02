#ifndef TRANSQUE_LINUX_STARTUP_OBSERVATION_H_
#define TRANSQUE_LINUX_STARTUP_OBSERVATION_H_
#include <flutter_linux/flutter_linux.h>
void transque_startup_begin();
void transque_startup_mark(int stage, bool failed = false);
FlValue* transque_startup_snapshot();
#endif
