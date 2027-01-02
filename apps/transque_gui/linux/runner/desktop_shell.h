#ifndef TRANSQUE_LINUX_DESKTOP_SHELL_H_
#define TRANSQUE_LINUX_DESKTOP_SHELL_H_

#include <flutter_linux/flutter_linux.h>
#include <gtk/gtk.h>

// First-launch size; a window still at this size has not been resized.
inline constexpr int kTransqueDefaultWindowWidth = 1280;
inline constexpr int kTransqueDefaultWindowHeight = 800;

void transque_register_desktop_shell(GtkApplication* application, GtkWindow* window,
                                   FlBinaryMessenger* messenger);
void transque_desktop_open_uri(const char* uri);

#endif
