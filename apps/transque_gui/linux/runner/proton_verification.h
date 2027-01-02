#ifndef TRANSQUE_LINUX_PROTON_VERIFICATION_H_
#define TRANSQUE_LINUX_PROTON_VERIFICATION_H_
#include <flutter_linux/flutter_linux.h>
#include <gtk/gtk.h>
bool transque_proton_verification_method(GtkWindow* parent, FlMethodCall* call);
void transque_proton_verification_cancel();
#endif
