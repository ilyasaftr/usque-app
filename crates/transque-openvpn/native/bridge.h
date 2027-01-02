#ifndef TRANSQUE_OPENVPN_BRIDGE_H
#define TRANSQUE_OPENVPN_BRIDGE_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct transque_ovpn_session transque_ovpn_session;
typedef void (*transque_ovpn_notify)(void *context);
typedef struct {
    uint32_t kind;
    uint32_t code;
    uint64_t generation;
    uint32_t length;
    uint32_t mtu;
    char ipv4[48];
    char ipv6[48];
    char dns[8][48];
} transque_ovpn_event;

/* Pointers remain owned by the caller; input buffers are copied before return.
 * run has one caller. push/pop/stop may run concurrently with it. destroy must
 * follow run's return and the termination of all other calls. No exception
 * crosses this ABI. No API opens a socket or creates a system TUN. */
transque_ovpn_session *transque_ovpn_create(const uint8_t *config, size_t length,
                                    const char *remote, uint16_t port,
                                    const char *username, const char *password, const char *key_password, uint32_t disable_client_cert,
                                    transque_ovpn_notify notify, void *context);
int transque_ovpn_run(transque_ovpn_session *session);
void transque_ovpn_stop(transque_ovpn_session *session);
void transque_ovpn_destroy(transque_ovpn_session *session);
int transque_ovpn_push(transque_ovpn_session *session, uint32_t kind, uint64_t generation,
                    const uint8_t *data, size_t length);
int transque_ovpn_pop(transque_ovpn_session *session, transque_ovpn_event *event,
                   uint8_t *data, size_t capacity);
int transque_ovpn_pop_filtered(transque_ovpn_session *session, transque_ovpn_event *event,
                            uint8_t *data, size_t capacity, uint32_t mask);
size_t transque_ovpn_event_size(void);
#ifdef __cplusplus
}
#endif
#endif
