// Windows development probe and optional game worker. Player builds use only
// their embedded non-privileged game client, never the developer's DPAPI file.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <wincrypt.h>
#include <bcrypt.h>
#include <stdio.h>
#include <ctype.h>
#include <conio.h>
#include <stdint.h>
#include <string.h>
#include <eos_sdk.h>
#include <eos_version.h>
#include <eos_lobby.h>
#include <eos_p2p.h>
#include "bridge.h"

static int worker;
#define printf(...) fprintf(worker ? stderr : stdout, __VA_ARGS__)
#define puts(label) printf("%s\n", label)
static const char *bucket(void) { return worker ? "albw-coop-1" : "albw-test-17"; }

typedef struct {
    char value[5][65];
} Config;

static int parse_config(Config *cfg, const BYTE *bytes, DWORD size) {
    int row = 0, col = 0;
    for (DWORD i = 0; i < size; ++i) {
        BYTE b = bytes[i];
        if (b == '\n') {
            if (col < 8 || ++row >= 5) return 0;
            col = 0;
        } else {
            if (col >= 64 || b < 33 || b > 126) return 0;
            cfg->value[row][col++] = (char)b;
        }
    }
    return row == 4 && col >= 8;
}

static int load_config(Config *cfg) {
#ifdef ALBW_PLAYER
    HRSRC res = FindResourceW(NULL, MAKEINTRESOURCEW(181), MAKEINTRESOURCEW(10));
    if (!res) return 0;
    HGLOBAL data = LoadResource(NULL, res);
    const BYTE *bytes = data ? LockResource(data) : NULL;
    return bytes && parse_config(cfg, bytes, SizeofResource(NULL, res));
#else
    wchar_t path[MAX_PATH];
    DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", path, MAX_PATH);
    if (!n || n >= MAX_PATH - 20) return 0;
    wcscat(path, L"\\ALBW\\eos-dev.dat");
    FILE *f = _wfopen(path, L"rb");
    if (!f) return 0;
    BYTE bytes[4096];
    DATA_BLOB input = { (DWORD)fread(bytes, 1, sizeof(bytes), f), bytes };
    fclose(f);
    DATA_BLOB plain = {0};
    if (!input.cbData || input.cbData == sizeof(bytes) ||
        !CryptUnprotectData(&input, NULL, NULL, NULL, NULL, CRYPTPROTECT_UI_FORBIDDEN, &plain)) return 0;
    int ok = parse_config(cfg, plain.pbData, plain.cbData);
    SecureZeroMemory(plain.pbData, plain.cbData);
    LocalFree(plain.pbData);
    return ok;
#endif
}

typedef struct {
    EOS_EResult result;
    EOS_ProductUserId user;
    EOS_ContinuanceToken token;
    char lobby_id[EOS_LOBBY_MAX_LOBBYIDOVERRIDE_LENGTH + 1];
    int done;
} Reply;

static void finish(Reply *reply, EOS_EResult result) {
    reply->result = result;
    reply->done = EOS_EResult_IsOperationComplete(result);
}

static void EOS_CALL device_ready(const EOS_Connect_CreateDeviceIdCallbackInfo *info) {
    finish(info->ClientData, info->ResultCode);
}
static void EOS_CALL logged_in(const EOS_Connect_LoginCallbackInfo *info) {
    Reply *reply = info->ClientData;
    reply->user = info->LocalUserId;
    reply->token = info->ContinuanceToken;
    finish(reply, info->ResultCode);
}
static void EOS_CALL user_ready(const EOS_Connect_CreateUserCallbackInfo *info) {
    Reply *reply = info->ClientData;
    reply->user = info->LocalUserId;
    finish(reply, info->ResultCode);
}
static void EOS_CALL created(const EOS_Lobby_CreateLobbyCallbackInfo *info) {
    Reply *reply = info->ClientData;
    if (info->ResultCode == EOS_Success && info->LobbyId && strlen(info->LobbyId) < sizeof(reply->lobby_id))
        strcpy(reply->lobby_id, info->LobbyId);
    finish(reply, info->ResultCode);
}
static void EOS_CALL destroyed(const EOS_Lobby_DestroyLobbyCallbackInfo *info) {
    finish(info->ClientData, info->ResultCode);
}
static void EOS_CALL nat_ready(const EOS_P2P_OnQueryNATTypeCompleteInfo *info) {
    finish(info->ClientData, info->ResultCode);
}

static EOS_EResult wait_for(EOS_HPlatform platform, Reply *reply) {
    ULONGLONG start = GetTickCount64();
    while (!reply->done && GetTickCount64() - start < 30000) {
        EOS_Platform_Tick(platform);
        Sleep(10);
    }
    if (!reply->done) return EOS_TimedOut;
    reply->done = 0;
    return reply->result;
}

static int check(const char *label, EOS_EResult result) {
    printf("%s %s\n", label, EOS_EResult_ToString(result));
    return result == EOS_Success;
}

static void EOS_CALL found(const EOS_LobbySearch_FindCallbackInfo *info) {
    finish(info->ClientData, info->ResultCode);
}

// Ask for exactly one lobby by ID. No public listing or join-by-ID override.
static EOS_ProductUserId lookup(EOS_HPlatform platform, EOS_HLobby lobby, const char *code, Reply *r) {
    EOS_Lobby_CreateLobbySearchOptions create = {
        .ApiVersion = EOS_LOBBY_CREATELOBBYSEARCH_API_LATEST, .MaxResults = 1
    };
    EOS_HLobbySearch search = NULL;
    if (!check("SearchHandle", EOS_Lobby_CreateLobbySearch(lobby, &create, &search))) return NULL;
    EOS_ProductUserId owner = NULL;
    EOS_LobbySearch_SetLobbyIdOptions id = {
        .ApiVersion = EOS_LOBBYSEARCH_SETLOBBYID_API_LATEST, .LobbyId = code
    };
    if (!check("SearchId", EOS_LobbySearch_SetLobbyId(search, &id))) goto done;
    EOS_LobbySearch_FindOptions find = {
        .ApiVersion = EOS_LOBBYSEARCH_FIND_API_LATEST, .LocalUserId = r->user
    };
    EOS_LobbySearch_Find(search, &find, r, found);
    if (!check("FindByCode", wait_for(platform, r))) goto done;
    EOS_LobbySearch_GetSearchResultCountOptions count = {
        .ApiVersion = EOS_LOBBYSEARCH_GETSEARCHRESULTCOUNT_API_LATEST
    };
    if (EOS_LobbySearch_GetSearchResultCount(search, &count) != 1) {
        puts("No matching room");
        goto done;
    }
    EOS_LobbySearch_CopySearchResultByIndexOptions copy = {
        .ApiVersion = EOS_LOBBYSEARCH_COPYSEARCHRESULTBYINDEX_API_LATEST
    };
    EOS_HLobbyDetails details = NULL;
    if (!check("SearchResult", EOS_LobbySearch_CopySearchResultByIndex(search, &copy, &details))) goto done;
    EOS_LobbyDetails_CopyInfoOptions read = { .ApiVersion = EOS_LOBBYDETAILS_COPYINFO_API_LATEST };
    EOS_LobbyDetails_Info *info = NULL;
    if (check("SearchInfo", EOS_LobbyDetails_CopyInfo(details, &read, &info))) {
        if (info->LobbyId && !strcmp(info->LobbyId, code) && info->BucketId &&
            !strcmp(info->BucketId, bucket()) && info->PermissionLevel == EOS_LPL_JOINVIAPRESENCE)
            owner = info->LobbyOwnerUserId;
        EOS_LobbyDetails_Info_Release(info);
    }
    EOS_LobbyDetails_Release(details);
done:
    EOS_LobbySearch_Release(search);
    return owner;
}

static int inspect(EOS_HLobby lobby, const Reply *r) {
    EOS_HLobbyDetails details = NULL;
    EOS_Lobby_CopyLobbyDetailsHandleOptions copy = {
        .ApiVersion = EOS_LOBBY_COPYLOBBYDETAILSHANDLE_API_LATEST,
        .LocalUserId = r->user, .LobbyId = r->lobby_id,
    };
    if (!check("LobbyHandle", EOS_Lobby_CopyLobbyDetailsHandle(lobby, &copy, &details))) return 0;
    EOS_LobbyDetails_CopyInfoOptions read = { .ApiVersion = EOS_LOBBYDETAILS_COPYINFO_API_LATEST };
    EOS_LobbyDetails_Info *info = NULL;
    int ok = check("LobbyInfo", EOS_LobbyDetails_CopyInfo(details, &read, &info));
    if (ok) {
        ok = info->MaxMembers == 3 && info->PermissionLevel == EOS_LPL_JOINVIAPRESENCE &&
             !info->bAllowHostMigration && !info->bRTCRoomEnabled && info->LobbyOwnerUserId == r->user;
        EOS_LobbyDetails_Info_Release(info);
    }
    EOS_LobbyDetails_Release(details);
    return ok;
}

// Diagnostic channel for one guest. No game data or save state is exchanged.
typedef struct {
    EOS_ProductUserId local, remote;
    EOS_P2P_SocketId socket;
    EOS_ENetworkConnectionType route;
} Pair;

static void EOS_CALL incoming(const EOS_P2P_OnIncomingConnectionRequestInfo *info) {
    Pair *pair = info->ClientData;
    if (!pair->remote && info->LocalUserId == pair->local && info->RemoteUserId != pair->local &&
        info->SocketId && !strcmp(info->SocketId->SocketName, pair->socket.SocketName))
        pair->remote = info->RemoteUserId;
}

static void EOS_CALL connected(const EOS_P2P_OnPeerConnectionEstablishedInfo *info) {
    Pair *pair = info->ClientData;
    if (info->LocalUserId == pair->local && info->RemoteUserId == pair->remote &&
        info->SocketId && !strcmp(info->SocketId->SocketName, pair->socket.SocketName)) {
        pair->route = info->NetworkType;
        puts(pair->route == EOS_NCT_RelayedConnection ? "Route: relay" : "Route: direct");
    }
}

static int read_key(void) {
    HANDLE input = GetStdHandle(STD_INPUT_HANDLE);
    if (GetFileType(input) == FILE_TYPE_PIPE) {
        DWORD available = 0;
        if (!PeekNamedPipe(input, NULL, 0, NULL, &available, NULL)) return 'n';
        return available ? getchar() : 0;
    }
    return _kbhit() ? _getch() : 0;
}

static int approve(EOS_HPlatform platform, EOS_HP2P p2p, Pair *pair, const char *code) {
    EOS_P2P_AddNotifyPeerConnectionRequestOptions listen = {
        .ApiVersion = EOS_P2P_ADDNOTIFYPEERCONNECTIONREQUEST_API_LATEST,
        .LocalUserId = pair->local, .SocketId = &pair->socket
    };
    EOS_NotificationId notice = EOS_P2P_AddNotifyPeerConnectionRequest(p2p, &listen, pair, incoming);
    if (notice == EOS_INVALID_NOTIFICATIONID) return 0;
    printf("Code: %.4s-%.4s\n", code, code+4);
    ULONGLONG start = GetTickCount64();
    while (!pair->remote && GetTickCount64() - start < 120000) {
        EOS_Platform_Tick(platform);
        int key = read_key();
        if (key == 27 || key == 'n' || key == 'N') break;
        Sleep(10);
    }
    EOS_P2P_RemoveNotifyPeerConnectionRequest(p2p, notice);
    if (!pair->remote) return 0;
    puts("Accept test guest? [Y/N]");
    start = GetTickCount64();
    while (GetTickCount64() - start < 30000) {
        EOS_Platform_Tick(platform);
        int key = read_key();
        if (key == 'n' || key == 'N' || key == 27) return 0;
        if (key == 'y' || key == 'Y') {
            EOS_P2P_AcceptConnectionOptions accept = {
                .ApiVersion = EOS_P2P_ACCEPTCONNECTION_API_LATEST, .LocalUserId = pair->local,
                .RemoteUserId = pair->remote, .SocketId = &pair->socket
            };
            return check("Approved", EOS_P2P_AcceptConnection(p2p, &accept));
        }
        Sleep(10);
    }
    return 0;
}

static int send_frame(EOS_HP2P p2p, const Pair *pair, const uint8_t *frame, uint32_t length) {
    EOS_P2P_SendPacketOptions options = {
        .ApiVersion = EOS_P2P_SENDPACKET_API_LATEST, .LocalUserId = pair->local,
        .RemoteUserId = pair->remote, .SocketId = &pair->socket, .Channel = 17,
        .DataLengthBytes = length, .Data = frame, .bAllowDelayedDelivery = EOS_TRUE,
        .Reliability = EOS_PR_ReliableOrdered
    };
    EOS_EResult result = EOS_P2P_SendPacket(p2p, &options);
    return result == EOS_Success || check("Send", result);
}

// Exercise a full-size LAN message across a much smaller EOS packet boundary.
// This is a fixed diagnostic transfer, not a game wire format.
enum { BLOCK_BYTES = 65536, PART_BYTES = EOS_P2P_MAX_PACKET_SIZE - 2 };
_Static_assert(PART_BYTES > 0 && (BLOCK_BYTES + PART_BYTES - 1) / PART_BYTES <= 256, "part index");

static int send_block(EOS_HP2P p2p, const Pair *pair, uint8_t tag, const uint8_t *block) {
    uint8_t frame[EOS_P2P_MAX_PACKET_SIZE] = { tag, 0 };
    for (size_t offset = 0; offset < BLOCK_BYTES; offset += PART_BYTES) {
        size_t size = BLOCK_BYTES - offset;
        if (size > PART_BYTES) size = PART_BYTES;
        frame[1] = (uint8_t)(offset / PART_BYTES);
        memcpy(frame + 2, block + offset, size);
        if (!send_frame(p2p, pair, frame, (uint32_t)size + 2)) return 0;
    }
    return 1;
}

static int exchange(EOS_HPlatform platform, EOS_HP2P p2p, Pair *pair, int host) {
    uint8_t block[BLOCK_BYTES];
    uint8_t frame[EOS_P2P_MAX_PACKET_SIZE];
    uint8_t channel = 17;
    EOS_P2P_ReceivePacketOptions receive = {
        .ApiVersion = EOS_P2P_RECEIVEPACKET_API_LATEST,
        .LocalUserId = pair->local, .MaxDataSizeBytes = sizeof(frame), .RequestedChannel = &channel
    };
    // Only a tiny hello may be queued before approval.
    const uint8_t hello[] = { 1, 17 };
    if (!host && !send_frame(p2p, pair, hello, sizeof(hello))) return 0;
    int expected = host ? 1 : 2;
    size_t offset = 0;
    ULONGLONG start = GetTickCount64();
    while (GetTickCount64() - start < 45000) {
        EOS_Platform_Tick(platform);
        EOS_ProductUserId from = NULL;
        EOS_P2P_SocketId socket = { .ApiVersion = EOS_P2P_SOCKETID_API_LATEST };
        uint8_t received_channel;
        uint32_t length;
        EOS_EResult status = EOS_P2P_ReceivePacket(p2p, &receive, &from, &socket, &received_channel, frame, &length);
        if (status == EOS_NotFound) { Sleep(5); continue; }
        if (status != EOS_Success) return check("Receive", status);
        if (from != pair->remote || strcmp(socket.SocketName, pair->socket.SocketName) ||
            received_channel != channel) continue;
        if (length < 2 || frame[0] != expected) return 0;
        if (expected == 1) {
            if (length != sizeof(hello) || memcmp(frame, hello, length)) return 0;
            if (BCryptGenRandom(NULL, block, sizeof(block), BCRYPT_USE_SYSTEM_PREFERRED_RNG) != 0) return 0;
            if (!send_block(p2p, pair, 2, block)) return 0;
            expected = 3;
            continue;
        }
        if (expected == 4) return length == 2 && frame[1] == 17;
        size_t size = BLOCK_BYTES - offset;
        if (size > PART_BYTES) size = PART_BYTES;
        if (length != size + 2 || frame[1] != offset / PART_BYTES) return 0;
        if (!host) memcpy(block + offset, frame + 2, size);
        else if (memcmp(block + offset, frame + 2, size)) return 0;
        offset += size;
        if (offset != BLOCK_BYTES) continue;
        if (!host) {
            if (!send_block(p2p, pair, 3, block)) return 0;
            expected = 4;
            continue;
        }
        puts("65536 bytes verified");
        const uint8_t ack[] = { 4, 17 };
        if (!send_frame(p2p, pair, ack, sizeof(ack))) return 0;
        for (int i = 0; i < 100; ++i) { EOS_Platform_Tick(platform); Sleep(10); }
        return 1;
    }
    puts("Peer exchange timed out");
    return 0;
}

static int run_pair(EOS_HPlatform platform, EOS_HP2P p2p, EOS_ProductUserId local,
                    EOS_ProductUserId owner, const char *code, int relay) {
    int host = owner == NULL;
    if (owner == local) { puts("Two different devices are required"); return 0; }
    Pair pair = { .local = local, .remote = owner, .socket = { .ApiVersion = EOS_P2P_SOCKETID_API_LATEST } };
    snprintf(pair.socket.SocketName, sizeof(pair.socket.SocketName), "ALBW17%s", code);
    EOS_P2P_AddNotifyPeerConnectionEstablishedOptions listen = {
        .ApiVersion = EOS_P2P_ADDNOTIFYPEERCONNECTIONESTABLISHED_API_LATEST,
        .LocalUserId = local, .SocketId = &pair.socket
    };
    EOS_NotificationId notice = EOS_P2P_AddNotifyPeerConnectionEstablished(p2p, &listen, &pair, connected);
    if (notice == EOS_INVALID_NOTIFICATIONID) return 0;
    int ok = (!host || approve(platform, p2p, &pair, code)) && exchange(platform, p2p, &pair, host);
    EOS_P2P_RemoveNotifyPeerConnectionEstablished(p2p, notice);
    if (pair.remote) {
        EOS_P2P_CloseConnectionOptions close = {
            .ApiVersion = EOS_P2P_CLOSECONNECTION_API_LATEST, .LocalUserId = local,
            .RemoteUserId = pair.remote, .SocketId = &pair.socket
        };
        EOS_P2P_CloseConnection(p2p, &close);
    }
    ok = ok && (pair.route == EOS_NCT_RelayedConnection || (!relay && pair.route == EOS_NCT_DirectConnection));
    puts(ok ? "Peer exchange verified" : "Peer exchange failed or refused");
    return ok;
}

static int read_code(char code[9]) {
    char input[36];
    puts("Enter the room code:");
    if (!fgets(input, sizeof(input), stdin)) return 0;
    input[strcspn(input, "\r\n")] = 0;
    if (strlen(input) > 32) return 0;
    int length = 0;
    for (const char *p = input; *p; ++p) {
        if (*p == ' ' || *p == '-') continue;
        int c = toupper((unsigned char)*p);
        if (length == 8 || !strchr("ABCDEFGHJKLMNPQRSTUVWXYZ23456789", c)) return 0;
        code[length++] = (char)c;
    }
    return length == 8;
}

static int probe(EOS_HPlatform platform, Reply *r, int host, int join, int relay, char code[9]) {
    EOS_HConnect connect = EOS_Platform_GetConnectInterface(platform);
    EOS_HLobby lobby = EOS_Platform_GetLobbyInterface(platform);
    EOS_HP2P p2p = EOS_Platform_GetP2PInterface(platform);
    if (!connect || !lobby || !p2p) return 0;
    EOS_Connect_CreateDeviceIdOptions device = {
        .ApiVersion = EOS_CONNECT_CREATEDEVICEID_API_LATEST, .DeviceModel = "Windows PC"
    };
    EOS_Connect_CreateDeviceId(connect, &device, r, device_ready);
    EOS_EResult result = wait_for(platform, r);
    if (result == EOS_DuplicateNotAllowed) puts("Device reused");
    else if (!check("Device", result)) return 0;
    EOS_Connect_Credentials credentials = {
        .ApiVersion = EOS_CONNECT_CREDENTIALS_API_LATEST, .Type = EOS_ECT_DEVICEID_ACCESS_TOKEN
    };
    EOS_Connect_UserLoginInfo local = {
        .ApiVersion = EOS_CONNECT_USERLOGININFO_API_LATEST, .DisplayName = "ALBW Test"
    };
    EOS_Connect_LoginOptions login = {
        .ApiVersion = EOS_CONNECT_LOGIN_API_LATEST, .Credentials = &credentials, .UserLoginInfo = &local
    };
    EOS_Connect_Login(connect, &login, r, logged_in);
    result = wait_for(platform, r);
    if (result == EOS_InvalidUser && r->token) {
        EOS_Connect_CreateUserOptions create = {
            .ApiVersion = EOS_CONNECT_CREATEUSER_API_LATEST, .ContinuanceToken = r->token
        };
        EOS_Connect_CreateUser(connect, &create, r, user_ready);
        result = wait_for(platform, r);
    }
    if (!check("Connect", result) || !r->user) return 0;
    if (relay) {
        EOS_P2P_SetRelayControlOptions force = {
            .ApiVersion = EOS_P2P_SETRELAYCONTROL_API_LATEST, .RelayControl = EOS_RC_ForceRelays
        };
        if (!check("ForceRelay", EOS_P2P_SetRelayControl(p2p, &force))) return 0;
    }
    EOS_P2P_GetRelayControlOptions get = { .ApiVersion = EOS_P2P_GETRELAYCONTROL_API_LATEST };
    EOS_ERelayControl mode;
    if (!check("RelayPolicy", EOS_P2P_GetRelayControl(p2p, &get, &mode)) || mode == EOS_RC_NoRelays) return 0;

    if (join) {
        EOS_ProductUserId owner = lookup(platform, lobby, code, r);
        if (worker && !owner) { output(FAILED, 2, NULL, 0); return 0; }
        if (worker) return bridge_session(platform, p2p, r->user, owner, code);
        return owner && run_pair(platform, p2p, r->user, owner, code, relay);
    }
    // Same 32 symbols and eight characters as room::online::Code.
    if (!worker && BCryptGenRandom(NULL, (BYTE *)code, 8, BCRYPT_USE_SYSTEM_PREFERRED_RNG) != 0) return 0;
    if (!worker) for (int i = 0; i < 8; ++i) code[i] = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"[code[i] & 31];
    EOS_Lobby_CreateLobbyOptions create = {
        .ApiVersion = EOS_LOBBY_CREATELOBBY_API_LATEST, .LocalUserId = r->user,
        .MaxLobbyMembers = 3, .PermissionLevel = EOS_LPL_JOINVIAPRESENCE,
        .BucketId = bucket(), .LobbyId = code, .bDisableHostMigration = EOS_TRUE,
    };
    EOS_Lobby_CreateLobby(lobby, &create, r, created);
    if (!check("CreateUnlistedLobby", wait_for(platform, r))) return 0;
    int ok = !strcmp(code, r->lobby_id) && inspect(lobby, r);
    Reply search = { .user = r->user };
    if (ok) {
        ok = lookup(platform, lobby, code, &search) == r->user;
        puts(ok ? "Verified owner by code" : "Owner lookup failed");
    }
    if (ok && worker) ok = bridge_session(platform, p2p, r->user, NULL, code);
    else if (ok && host) ok = run_pair(platform, p2p, r->user, NULL, code, relay);
    EOS_Lobby_DestroyLobbyOptions destroy = {
        .ApiVersion = EOS_LOBBY_DESTROYLOBBY_API_LATEST, .LocalUserId = r->user,
        .LobbyId = r->lobby_id[0] ? r->lobby_id : code
    };
    EOS_Lobby_DestroyLobby(lobby, &destroy, r, destroyed);
    if (!check("DestroyLobby", wait_for(platform, r)) || !ok) return 0;
    if (worker) return 1;
    EOS_P2P_QueryNATTypeOptions query = { .ApiVersion = EOS_P2P_QUERYNATTYPE_API_LATEST };
    EOS_P2P_QueryNATType(p2p, &query, r, nat_ready);
    return check("NATQuery", wait_for(platform, r));
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IONBF, 0);
    int offline = argc == 2 && !strcmp(argv[1], "--offline");
    int host = argc >= 2 && !strcmp(argv[1], "--host");
    int join = argc >= 2 && !strcmp(argv[1], "--join");
    int relay = argc == 3 && !strcmp(argv[2], "--relay");
    if (argc == 2 && (!strcmp(argv[1], "--game-host") || !strcmp(argv[1], "--game-join"))) {
        worker = 1;
        host = !strcmp(argv[1], "--game-host");
        join = !host;
        relay = 1;
    }
#ifdef ALBW_PLAYER
    if (argc == 2 && !strcmp(argv[1], "--check-player")) {
        Config check_config = {0};
        int ok = load_config(&check_config);
        SecureZeroMemory(&check_config, sizeof(check_config));
        return ok ? 0 : 1;
    }
    if (!worker && !offline) return 2;
#endif
    if (host || join) {
        if (argc != 2 && !relay) return 2;
    } else if (!offline && !(argc == 2 && !strcmp(argv[1], "--test"))) return 2;
    char code[9] = {0};
    if (worker) {
        DWORD n;
        if (!ReadFile(GetStdHandle(STD_INPUT_HANDLE), code, 8, &n, NULL) || n != 8 ||
            strspn(code, "ABCDEFGHJKLMNPQRSTUVWXYZ23456789") != 8) return 2;
    }
    if (!worker && join && !read_code(code)) { puts("Invalid code"); return 2; }
    Config cfg = {0};
    if (!offline && !load_config(&cfg)) {
        SecureZeroMemory(&cfg, sizeof(cfg));
        if (worker) output(FAILED, 1, NULL, 0);
        puts("Missing or invalid local configuration");
        return 2;
    }
    printf("SDK %s\n", EOS_GetVersion());
    EOS_InitializeOptions init = {
        .ApiVersion = EOS_INITIALIZE_API_LATEST, .ProductName = "ALBW", .ProductVersion = "0.3.1"
    };
    if (!check("Initialize", EOS_Initialize(&init))) {
        SecureZeroMemory(&cfg, sizeof(cfg));
        return 1;
    }
    int ok = offline;
    if (!offline) {
        EOS_Platform_Options options = {
            .ApiVersion = EOS_PLATFORM_OPTIONS_API_LATEST,
            .ProductId = cfg.value[0], .SandboxId = cfg.value[1], .DeploymentId = cfg.value[2],
            .ClientCredentials = { .ClientId = cfg.value[3], .ClientSecret = cfg.value[4] },
            .Flags = EOS_PF_DISABLE_OVERLAY
        };
        EOS_HPlatform platform = EOS_Platform_Create(&options);
        if (platform) {
            Reply reply = {0};
            ok = probe(platform, &reply, host, join, relay, code);
            EOS_Platform_Release(platform);
        } else puts("Platform creation failed");
    }
    SecureZeroMemory(&cfg, sizeof(cfg));
    return check("Shutdown", EOS_Shutdown()) && ok ? 0 : 1;
}
