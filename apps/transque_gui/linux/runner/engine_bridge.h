#ifndef TRANSQUE_LINUX_ENGINE_BRIDGE_H_
#define TRANSQUE_LINUX_ENGINE_BRIDGE_H_

#include <flutter_linux/flutter_linux.h>

// Returns true when the bridge owns the asynchronous method response.
bool transque_engine_method(FlMethodCall* call);
void transque_register_engine_events(FlBinaryMessenger* messenger);

#endif
