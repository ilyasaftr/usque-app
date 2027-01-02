#ifndef TRANSQUE_MACOS_RUNTIME_H
#define TRANSQUE_MACOS_RUNTIME_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct TransqueMacosRuntime TransqueMacosRuntime;
typedef struct TransqueMacosPolicy TransqueMacosPolicy;
typedef struct { uint8_t *data; size_t len; } TransqueMacosBuffer;
/* May run concurrently on Rust workers. Zero only after OS completion. */
typedef int32_t (*TransqueMacosPlatformCallback)(void *, const uint8_t *, size_t);
typedef int32_t (*TransqueMacosCredentialCallback)(void *, const uint8_t *, size_t, uint8_t *, size_t, size_t *);
uint32_t transque_macos_protocol_version(void);
TransqueMacosRuntime *transque_macos_runtime_create(TransqueMacosPlatformCallback, void *);
TransqueMacosRuntime *transque_macos_runtime_create_with_broker(TransqueMacosPlatformCallback, TransqueMacosCredentialCallback, void *);
int32_t transque_macos_runtime_command(TransqueMacosRuntime *, const uint8_t *, size_t, TransqueMacosBuffer *);
int32_t transque_macos_runtime_snapshot(TransqueMacosRuntime *, TransqueMacosBuffer *);
/* 0 queued, -2 backpressure, -3 not connected. */
int32_t transque_macos_runtime_send_packet(TransqueMacosRuntime *, const uint8_t *, size_t);
/* 1 packet, 0 empty, negative error. */
int32_t transque_macos_runtime_receive_packet(TransqueMacosRuntime *, TransqueMacosBuffer *);
void transque_macos_buffer_free(TransqueMacosBuffer);
/* Explicit Stop must complete first for intentional network restoration. */
void transque_macos_runtime_destroy(TransqueMacosRuntime *);
TransqueMacosPolicy *transque_macos_policy_new_json(const uint8_t *, size_t);
/* 0 PROXY, 1 DIRECT, 2 REJECT, -1 invalid (reject). */
int32_t transque_macos_policy_route_host(const TransqueMacosPolicy *, const uint8_t *, size_t);
int32_t transque_macos_policy_route_ip(const TransqueMacosPolicy *, const uint8_t *, size_t);
int32_t transque_macos_policy_route_flow(const TransqueMacosPolicy *, const uint8_t *, size_t, const uint8_t *, size_t);
void transque_macos_policy_free(TransqueMacosPolicy *);
#ifdef __cplusplus
}
#endif
#endif
