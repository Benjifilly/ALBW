// Private pipe between the ALBW session thread and its optional EOS worker.
// [command, peer handle, length (u16 LE), bytes]. No addresses or EOS IDs
// are accepted from the game. A handle belongs to one authenticated peer.
#include <io.h>
#include <fcntl.h>
enum { READY = 1, DATA = 2, CLOSE_PEER = 3, STOP = 4, FAILED = 5, ATTACHED = 6 };
typedef struct {
    EOS_ProductUserId user;
    uint8_t handle;
} Endpoint;
typedef struct {
    EOS_HP2P p2p;
    EOS_ProductUserId local;
    EOS_P2P_SocketId socket;
    Endpoint peers[4];
    uint8_t serial;
    int failed;
} Bridge;

static int output(uint8_t kind, uint8_t handle, const void *data, uint16_t len) {
    uint8_t buf[EOS_P2P_MAX_PACKET_SIZE + 4] = {kind, handle, (uint8_t)len, (uint8_t)(len >> 8)};
    if (len > EOS_P2P_MAX_PACKET_SIZE) return 0;
    if (len) memcpy(buf+4, data, len);
    DWORD written = 0;
    return WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), buf, 4u+len, &written, NULL) && written == 4u+len;
}

static void drop_peer(Bridge *b, Endpoint *p) {
    EOS_P2P_CloseConnectionOptions close = {
        .ApiVersion = EOS_P2P_CLOSECONNECTION_API_LATEST, .LocalUserId = b->local,
        .RemoteUserId = p->user, .SocketId = &b->socket
    };
    EOS_P2P_CloseConnection(b->p2p, &close);
    *p = (Endpoint){0};
}

static void EOS_CALL request_peer(const EOS_P2P_OnIncomingConnectionRequestInfo *info) {
    Bridge *b = info->ClientData;
    if (info->LocalUserId != b->local || !info->SocketId ||
        strcmp(info->SocketId->SocketName, b->socket.SocketName) ||
        !info->RemoteUserId || info->RemoteUserId == b->local) return;
    Endpoint *slot = NULL;
    for (int i = 0; i < 4; ++i) {
        if (b->peers[i].user == info->RemoteUserId) return;
        if (!b->peers[i].user) slot = &b->peers[i];
    }
    if (!slot || b->serial == UINT8_MAX) return;
    // The relay can carry a hello. Rust gates all gameplay on host approval.
    EOS_P2P_AcceptConnectionOptions accept = {
        .ApiVersion = EOS_P2P_ACCEPTCONNECTION_API_LATEST, .LocalUserId = b->local,
        .RemoteUserId = info->RemoteUserId, .SocketId = &b->socket
    };
    if (EOS_P2P_AcceptConnection(b->p2p, &accept) == EOS_Success) {
        *slot = (Endpoint){info->RemoteUserId, ++b->serial};
        if (!output(ATTACHED, slot->handle, NULL, 0)) b->failed = 1;
    }
}

static int pump(Bridge *b) {
    HANDLE pipe = GetStdHandle(STD_INPUT_HANDLE);
    uint8_t buf[EOS_P2P_MAX_PACKET_SIZE + 4];
    for (int n = 0; n < 128; ++n) {
        DWORD available, got;
        if (!PeekNamedPipe(pipe, buf, 4, &got, &available, NULL)) return 0;
        if (got < 4) break;
        DWORD len = buf[2] | ((DWORD)buf[3] << 8);
        if (len > EOS_P2P_MAX_PACKET_SIZE) return 0;
        if (available < len+4) break;
        if (!ReadFile(pipe, buf, len+4, &got, NULL) || got != len+4 || buf[0] == STOP) return 0;
        for (int i = 0; i < 4; ++i) {
            Endpoint *peer = &b->peers[i];
            if (!peer->user || peer->handle != buf[1]) continue;
            if (buf[0] == CLOSE_PEER) { drop_peer(b, peer); break; }
            if (buf[0] != DATA || !len) return 0;
            EOS_P2P_SendPacketOptions options = {
                .ApiVersion = EOS_P2P_SENDPACKET_API_LATEST, .LocalUserId = b->local,
                .RemoteUserId = peer->user, .SocketId = &b->socket, .Channel = 17,
                .DataLengthBytes = len, .Data = buf+4, .bAllowDelayedDelivery = EOS_TRUE,
                .Reliability = EOS_PR_ReliableOrdered
            };
            if (EOS_P2P_SendPacket(b->p2p, &options) != EOS_Success) {
                if (!output(CLOSE_PEER, peer->handle, NULL, 0)) return 0;
                drop_peer(b, peer);
            }
            break;
        }
    }
    const uint8_t channel = 17;
    EOS_P2P_ReceivePacketOptions options = {
        .ApiVersion = EOS_P2P_RECEIVEPACKET_API_LATEST, .LocalUserId = b->local,
        .MaxDataSizeBytes = EOS_P2P_MAX_PACKET_SIZE, .RequestedChannel = &channel
    };
    for (int n = 0; n < 128; ++n) {
        EOS_ProductUserId peer = NULL;
        EOS_P2P_SocketId socket = { .ApiVersion = EOS_P2P_SOCKETID_API_LATEST };
        uint8_t ch;
        uint32_t len;
        EOS_EResult result = EOS_P2P_ReceivePacket(b->p2p, &options, &peer, &socket, &ch, buf, &len);
        if (result == EOS_NotFound) break;
        if (result != EOS_Success) return 0;
        if (ch != channel || !peer || !len || strcmp(b->socket.SocketName, socket.SocketName)) continue;
        for (int i = 0; i < 4; ++i)
            if (b->peers[i].user == peer && !output(DATA, b->peers[i].handle, buf, (uint16_t)len)) return 0;
    }
    return !b->failed;
}

static int bridge_session(EOS_HPlatform platform, EOS_HP2P p2p, EOS_ProductUserId local,
                          EOS_ProductUserId owner, const char *code) {
    if (owner == local) return 0;
    Bridge b = { .local = local, .p2p = p2p, .socket = { .ApiVersion = EOS_P2P_SOCKETID_API_LATEST } };
    snprintf(b.socket.SocketName, sizeof(b.socket.SocketName), "ALBWcoop1%s", code);
    EOS_NotificationId notice = EOS_INVALID_NOTIFICATIONID;
    if (owner) b.peers[0] = (Endpoint){owner, 1};
    else {
        EOS_P2P_AddNotifyPeerConnectionRequestOptions listen = {
            .ApiVersion = EOS_P2P_ADDNOTIFYPEERCONNECTIONREQUEST_API_LATEST,
            .LocalUserId = local, .SocketId = &b.socket
        };
        notice = EOS_P2P_AddNotifyPeerConnectionRequest(p2p, &listen, &b, request_peer);
        if (notice == EOS_INVALID_NOTIFICATIONID) return 0;
    }
    if (output(READY, 0, code, 8)) {
        while (pump(&b)) {
            EOS_Platform_Tick(platform);
            Sleep(3);
        }
    }
    // Drain queued refusals / leave notifications before disconnecting.
    if (notice != EOS_INVALID_NOTIFICATIONID) EOS_P2P_RemoveNotifyPeerConnectionRequest(p2p, notice);
    for (int i = 0; i < 50; ++i) { EOS_Platform_Tick(platform); Sleep(5); }
    for (int i = 0; i < 4; ++i) if (b.peers[i].user) drop_peer(&b, &b.peers[i]);
    return 1;
}
