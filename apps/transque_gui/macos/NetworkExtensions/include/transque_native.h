#ifndef TRANSQUE_NATIVE_H
#define TRANSQUE_NATIVE_H
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#ifdef __OBJC__
@class NWEndpoint;
typedef NWEndpoint *TransqueLegacyEndpoint;
#endif
typedef struct { uint8_t *data; size_t len; } TransqueBuffer;
typedef int32_t (*TransquePlatformAction)(void *, const uint8_t *, size_t);
typedef int32_t (*TransqueCredentialCallback)(void *, const uint8_t *, size_t, uint8_t *, size_t, size_t *);
void *transque_macos_runtime_create(TransquePlatformAction, void *);
void *transque_macos_runtime_create_with_broker(TransquePlatformAction, TransqueCredentialCallback, void *);
int32_t transque_macos_runtime_command(void *, const uint8_t *, size_t, TransqueBuffer *);
int32_t transque_macos_runtime_snapshot(void *, TransqueBuffer *);
int32_t transque_macos_runtime_send_packet(void *, const uint8_t *, size_t);
int32_t transque_macos_runtime_send_session_packet(void *, const uint8_t *, size_t, const uint8_t *, size_t);
int32_t transque_macos_runtime_receive_packet(void *, TransqueBuffer *);
void transque_macos_buffer_free(TransqueBuffer);
void transque_macos_runtime_destroy(void *);
uint32_t transque_macos_protocol_version(void);
void *transque_macos_policy_new_json(const uint8_t *, size_t);
int32_t transque_macos_policy_route_host(void *, const uint8_t *, size_t);
int32_t transque_macos_policy_route_ip(void *, const uint8_t *, size_t);
int32_t transque_macos_policy_route_flow(void *, const uint8_t *, size_t, const uint8_t *, size_t);
void transque_macos_policy_free(void *);
/* The server verifies the audit token on every XPC message, never a PID. */
typedef char *(*TransqueControlHandler)(void *, const char *, const char *, const uint8_t *, size_t);
void *transque_native_xpc_listen(const char *, const char *, TransqueControlHandler, void *);
char *transque_native_xpc_call(const char *, const char *, const uint8_t *, size_t, uint32_t);
void *transque_native_xpc_open(const char *, const char *);
char *transque_native_xpc_request(void *, const uint8_t *, size_t, uint32_t);
void transque_native_xpc_close(void *);
void transque_native_xpc_set_callback(TransqueControlHandler, void *);
char *transque_native_xpc_callback(const uint8_t *, size_t, uint32_t);
char *transque_native_self_identity(void);
char *transque_native_audit_identity(const uint8_t *, size_t, const char *);
void transque_native_free(void *);
int32_t transque_native_bind_probe_socket(int32_t, uint32_t, char **);
#endif
