/* krusty native runtime, POSIX layer: `getaddrinfo` and `freeaddrinfo`, the name resolver a static
   program has no C library to supply. A name is looked up the way glibc's default `hosts: files dns`
   does: numeric addresses first, then /etc/hosts, then the nameservers of /etc/resolv.conf asked
   over UDP for A and AAAA records, with its search list and `ndots`, `timeout` and `attempts`
   options. A service is a number or a name of /etc/services. The answers are ordered as glibc's
   RFC 6724 sort orders them in the cases that matter here: a destination the host has no route to
   goes last, and IPv6 comes before IPv4. Not served: a response too long for UDP (its truncated
   records are used, TCP is not tried), `AI_ADDRCONFIG` (the host's interfaces are not read, so it
   changes nothing), and the rest of the RFC 6724 rules. Hand-written freestanding C; see
   krusty_posix.h. */
#include "krusty_posix.h"

/* Declared here, not in the header: a unit that also includes the host's <time.h> spells it differently. */
int clock_gettime(int clock, void *time);

#define KT_AF_UNSPEC 0
#define KT_AF_INET 2
#define KT_AF_INET6 10
#define KT_SOCK_STREAM 1
#define KT_SOCK_DGRAM 2
#define KT_SOCK_RAW 3
#define KT_SOCK_CLOEXEC 02000000
#define KT_IPPROTO_TCP 6
#define KT_IPPROTO_UDP 17

#define KT_AI_PASSIVE 0x1
#define KT_AI_CANONNAME 0x2
#define KT_AI_NUMERICHOST 0x4
#define KT_AI_V4MAPPED 0x8
#define KT_AI_ALL 0x10
#define KT_AI_ADDRCONFIG 0x20
#define KT_AI_NUMERICSERV 0x400

#define KT_EAI_BADFLAGS (-1)
#define KT_EAI_NONAME (-2)
#define KT_EAI_AGAIN (-3)
#define KT_EAI_FAIL (-4)
#define KT_EAI_FAMILY (-6)
#define KT_EAI_SOCKTYPE (-7)
#define KT_EAI_SERVICE (-8)
#define KT_EAI_ADDRFAMILY (-9)
#define KT_EAI_MEMORY (-10)

#define KT_SOL_SOCKET 1
#define KT_SO_RCVTIMEO 20

typedef struct KAddrInfo KAddrInfo;
struct KAddrInfo {
    int flags, family, socktype, protocol;
    unsigned length;
    void *address;
    char *canonical;
    KAddrInfo *next;
};

/* One resolved address: its family, 4 or 16 bytes, and whether a route to it exists. */
typedef struct {
    int family;
    unsigned char bytes[16];
    int reachable;
    unsigned scope; /* sin6_scope_id of a numeric `fe80::1%lo` */
} KAddress;

#define KT_MAX_ADDRESSES 64
#define KT_NAME_BYTES 256

typedef struct {
    KAddress addresses[KT_MAX_ADDRESSES];
    int count;
    char canonical[KT_NAME_BYTES];
} KResolved;

/* ---- small text helpers ------------------------------------------------------------------------ */

static int is_space(char c) { return c == ' ' || c == '\t' || c == '\r' || c == '\n'; }

static char lower(char c) { return c >= 'A' && c <= 'Z' ? (char)(c + 32) : c; }

static int equal_names(const char *left, const char *right) {
    while (*left != 0 && *right != 0 && lower(*left) == lower(*right)) {
        left++;
        right++;
    }
    return *left == *right;
}

/* Read a whole small file into `buffer`, NUL-terminated; its length, or -1. */
static long read_file(const char *path, char *buffer, size_t capacity) {
    int fd = open(path, KT_O_RDONLY);
    if (fd < 0) {
        return -1;
    }
    size_t used = 0;
    for (;;) {
        long got = read(fd, buffer + used, capacity - 1 - used);
        if (got <= 0) {
            break;
        }
        used += (size_t)got;
        if (used + 1 >= capacity) {
            break;
        }
    }
    close(fd);
    buffer[used] = 0;
    return (long)used;
}

/* The next whitespace-separated word of the line at `*cursor` (the line ends at a newline or a `#`),
   copied to `word`; 0 at the end of the line. */
static int next_word(const char **cursor, char *word, size_t capacity) {
    const char *at = *cursor;
    while (*at == ' ' || *at == '\t' || *at == '\r') {
        at++;
    }
    if (*at == 0 || *at == '\n' || *at == '#') {
        *cursor = at;
        return 0;
    }
    size_t length = 0;
    while (*at != 0 && !is_space(*at) && *at != '#') {
        if (length + 1 < capacity) {
            word[length++] = *at;
        }
        at++;
    }
    word[length] = 0;
    *cursor = at;
    return 1;
}

static const char *next_line(const char *at) {
    while (*at != 0 && *at != '\n') {
        at++;
    }
    return *at == '\n' ? at + 1 : at;
}

static long parse_number(const char *text, int *ok) {
    long value = 0;
    int digits = 0;
    while (*text >= '0' && *text <= '9') {
        value = value * 10 + (*text - '0');
        if (value > 0x7fffffff) {
            break;
        }
        text++;
        digits++;
    }
    *ok = digits > 0 && *text == 0;
    return value;
}

/* ---- results ---------------------------------------------------------------------------------- */

/* An IPv4 host in the forms `inet_aton` reads: one to four parts, each decimal, `0` octal or `0x`
   hexadecimal, the last part filling every remaining byte (`127.1`, `0x7f000001`, `1`). */
static int parse_ipv4_numeric(const char *text, unsigned char out[4]) {
    unsigned long parts[4];
    int count = 0;
    const char *at = text;
    for (;;) {
        unsigned long base = 10, value = 0;
        int digits = 0;
        if (at[0] == '0' && (at[1] == 'x' || at[1] == 'X')) {
            base = 16;
            at += 2;
        } else if (at[0] == '0' && at[1] != 0 && at[1] != '.') {
            base = 8;
            at++;
        }
        for (;; at++) {
            int digit;
            if (*at >= '0' && *at <= '9') {
                digit = *at - '0';
            } else if (base == 16 && lower(*at) >= 'a' && lower(*at) <= 'f') {
                digit = lower(*at) - 'a' + 10;
            } else {
                break;
            }
            if ((unsigned long)digit >= base) {
                return 0;
            }
            value = value * base + (unsigned long)digit;
            if (value > 0xFFFFFFFFul) {
                return 0;
            }
            digits++;
        }
        if (digits == 0 && !(base == 8 && at[-1] == '0')) {
            return 0;
        }
        if (count == 4) {
            return 0;
        }
        parts[count++] = value;
        if (*at == '.') {
            at++;
            continue;
        }
        break;
    }
    if (*at != 0) {
        return 0;
    }
    unsigned long last = parts[count - 1];
    unsigned long limit = count == 4 ? 0xFFul : 0xFFFFFFFFul >> (8 * (count - 1));
    if (last > limit) {
        return 0;
    }
    for (int at_part = 0; at_part < count - 1; at_part++) {
        if (parts[at_part] > 0xFF) {
            return 0;
        }
        out[at_part] = (unsigned char)parts[at_part];
    }
    for (int byte = 3; byte >= count - 1; byte--) {
        out[byte] = (unsigned char)(last & 0xFF);
        last >>= 8;
    }
    return 1;
}

/* An IPv6 host with an optional `%scope`, a number or an interface name of this machine. */
static int parse_ipv6_numeric(const char *text, unsigned char out[16], unsigned *scope) {
    char address[64];
    const char *percent = strchr(text, '%');
    size_t length = percent != NULL ? (size_t)(percent - text) : strlen(text);
    if (length == 0 || length >= sizeof(address)) {
        return 0;
    }
    memcpy(address, text, length);
    address[length] = 0;
    if (inet_pton(KT_AF_INET6, address, out) != 1) {
        return 0;
    }
    *scope = 0;
    if (percent == NULL) {
        return 1;
    }
    const char *name = percent + 1;
    if (*name == 0) {
        return 0;
    }
    int ok = 0;
    long number = parse_number(name, &ok);
    if (ok && name[0] >= '0' && name[0] <= '9') {
        const char *end = name;
        while (*end >= '0' && *end <= '9') {
            end++;
        }
        if (*end != 0) {
            return 0;
        }
        *scope = (unsigned)number;
        return 1;
    }
    char path[48];
    size_t name_length = strlen(name);
    if (name_length > 15) {
        return 0;
    }
    memcpy(path, "/sys/class/net/", 15);
    memcpy(path + 15, name, name_length);
    memcpy(path + 15 + name_length, "/ifindex", 9);
    char index[16];
    long index_length = read_file(path, index, sizeof(index));
    if (index_length <= 0) {
        return 0;
    }
    if (index[index_length - 1] == '\n') {
        index[index_length - 1] = 0;
    }
    number = parse_number(index, &ok);
    if (!ok || number <= 0) {
        return 0;
    }
    *scope = (unsigned)number;
    return 1;
}

/* The query id: unpredictable, from the kernel's random source; the clock and process id only if
   that source cannot be read. */
static unsigned query_id(void) {
    unsigned char random[2];
    int fd = open("/dev/urandom", KT_O_RDONLY);
    if (fd >= 0) {
        long got = read(fd, random, sizeof(random));
        close(fd);
        if (got == (long)sizeof(random)) {
            return (unsigned)random[0] << 8 | random[1];
        }
    }
    long now[2] = {0, 0};
    clock_gettime(0, now);
    return (unsigned)(now[1] ^ (now[0] << 7) ^ ((long)getpid() << 3)) & 0xFFFF;
}

static void add_address(KResolved *out, int family, const void *bytes) {
    size_t size = family == KT_AF_INET ? 4 : 16;
    for (int at = 0; at < out->count; at++) {
        if (out->addresses[at].family == family && memcmp(out->addresses[at].bytes, bytes, size) == 0) {
            return;
        }
    }
    if (out->count < KT_MAX_ADDRESSES) {
        out->addresses[out->count].family = family;
        out->addresses[out->count].reachable = 1;
        out->addresses[out->count].scope = 0;
        memset(out->addresses[out->count].bytes, 0, 16);
        memcpy(out->addresses[out->count].bytes, bytes, size);
        out->count++;
    }
}

static void set_canonical(KResolved *out, const char *name) {
    size_t length = strlen(name);
    if (length >= KT_NAME_BYTES) {
        length = KT_NAME_BYTES - 1;
    }
    memcpy(out->canonical, name, length);
    out->canonical[length] = 0;
}

/* ---- /etc/hosts -------------------------------------------------------------------------------- */

static int lookup_hosts(const char *name, int family, KResolved *out) {
    char *file = (char *)malloc(65536);
    if (file == NULL || read_file("/etc/hosts", file, 65536) < 0) {
        free(file);
        return 0;
    }
    int found = 0;
    for (const char *line = file; *line != 0; line = next_line(line)) {
        const char *cursor = line;
        char address[64];
        char word[KT_NAME_BYTES];
        if (!next_word(&cursor, address, sizeof(address))) {
            continue;
        }
        unsigned char bytes[16];
        int kind = 0;
        if (inet_pton(KT_AF_INET, address, bytes) == 1) {
            kind = KT_AF_INET;
        } else if (inet_pton(KT_AF_INET6, address, bytes) == 1) {
            kind = KT_AF_INET6;
        } else {
            continue;
        }
        int first = 1;
        char canonical[KT_NAME_BYTES];
        canonical[0] = 0;
        int matches = 0;
        while (next_word(&cursor, word, sizeof(word))) {
            if (first) {
                memcpy(canonical, word, strlen(word) + 1);
                first = 0;
            }
            if (equal_names(word, name)) {
                matches = 1;
            }
        }
        if (matches && (family == KT_AF_UNSPEC || family == kind)) {
            if (!found) {
                set_canonical(out, canonical);
            }
            found = 1;
            add_address(out, kind, bytes);
        }
    }
    free(file);
    return found;
}

/* ---- /etc/resolv.conf and the DNS query -------------------------------------------------------- */

typedef struct {
    int family;
    unsigned char address[16];
} KNameserver;

#define KT_MAX_NAMESERVERS 3
#define KT_MAX_SEARCH 6

typedef struct {
    KNameserver servers[KT_MAX_NAMESERVERS];
    int server_count;
    char search[KT_MAX_SEARCH][KT_NAME_BYTES];
    int search_count;
    int ndots;
    int timeout;
    int attempts;
} KResolverConfig;

static void read_resolver_config(KResolverConfig *config) {
    char *file = (char *)malloc(16384);
    config->server_count = 0;
    config->search_count = 0;
    config->ndots = 1;
    config->timeout = 5;
    config->attempts = 2;
    if (file != NULL && read_file("/etc/resolv.conf", file, 16384) >= 0) {
        for (const char *line = file; *line != 0; line = next_line(line)) {
            const char *cursor = line;
            char key[32];
            char value[KT_NAME_BYTES];
            if (!next_word(&cursor, key, sizeof(key))) {
                continue;
            }
            if (strcmp(key, "nameserver") == 0 && next_word(&cursor, value, sizeof(value))) {
                if (config->server_count < KT_MAX_NAMESERVERS) {
                    KNameserver *server = &config->servers[config->server_count];
                    if (inet_pton(KT_AF_INET, value, server->address) == 1) {
                        server->family = KT_AF_INET;
                        config->server_count++;
                    } else if (inet_pton(KT_AF_INET6, value, server->address) == 1) {
                        server->family = KT_AF_INET6;
                        config->server_count++;
                    }
                }
            } else if (strcmp(key, "search") == 0 || strcmp(key, "domain") == 0) {
                /* the last of `search` or `domain` wins, as the file is read in order */
                config->search_count = 0;
                while (config->search_count < KT_MAX_SEARCH &&
                       next_word(&cursor, value, sizeof(value))) {
                    memcpy(config->search[config->search_count++], value, strlen(value) + 1);
                    if (strcmp(key, "domain") == 0) {
                        break;
                    }
                }
            } else if (strcmp(key, "options") == 0) {
                while (next_word(&cursor, value, sizeof(value))) {
                    int ok;
                    if (strncmp(value, "ndots:", 6) == 0) {
                        long number = parse_number(value + 6, &ok);
                        if (ok) {
                            config->ndots = number > 15 ? 15 : (int)number;
                        }
                    } else if (strncmp(value, "timeout:", 8) == 0) {
                        long number = parse_number(value + 8, &ok);
                        if (ok) {
                            config->timeout = number > 30 ? 30 : (int)number;
                        }
                    } else if (strncmp(value, "attempts:", 9) == 0) {
                        long number = parse_number(value + 9, &ok);
                        if (ok) {
                            config->attempts = number > 5 ? 5 : (int)number;
                        }
                    }
                }
            }
        }
    }
    free(file);
    if (config->server_count == 0) {
        /* glibc's default with no nameserver line: the local host */
        config->servers[0].family = KT_AF_INET;
        memset(config->servers[0].address, 0, 16);
        config->servers[0].address[0] = 127;
        config->servers[0].address[3] = 1;
        config->server_count = 1;
    }
}

#define KT_DNS_A 1
#define KT_DNS_CNAME 5
#define KT_DNS_AAAA 28
#define KT_DNS_MESSAGE_BYTES 1232

static unsigned read16(const unsigned char *at) { return (unsigned)(at[0] << 8 | at[1]); }

/* Skip a possibly compressed name starting at `at`; the offset after it, or -1. */
static long skip_name(const unsigned char *message, size_t length, size_t at) {
    while (at < length) {
        unsigned char size = message[at];
        if (size == 0) {
            return (long)at + 1;
        }
        if ((size & 0xC0) == 0xC0) {
            return at + 2 <= length ? (long)at + 2 : -1;
        }
        at += (size_t)size + 1;
    }
    return -1;
}

/* Decode a possibly compressed name to dotted text; false when it is malformed or loops. */
static int read_name(const unsigned char *message, size_t length, size_t at, char *out) {
    size_t used = 0;
    int jumps = 0;
    while (at < length) {
        unsigned char size = message[at];
        if (size == 0) {
            out[used] = 0;
            return 1;
        }
        if ((size & 0xC0) == 0xC0) {
            if (at + 1 >= length || ++jumps > 16) {
                return 0;
            }
            at = (size_t)((size & 0x3F) << 8 | message[at + 1]);
            continue;
        }
        if (at + 1 + size > length || used + size + 2 >= KT_NAME_BYTES) {
            return 0;
        }
        if (used != 0) {
            out[used++] = '.';
        }
        for (unsigned index = 0; index < size; index++) {
            out[used++] = (char)message[at + 1 + index];
        }
        at += (size_t)size + 1;
    }
    return 0;
}

/* Ask the nameservers for `type` records of `name`. Returns 1 with the addresses and the canonical
   name added to `out`, 0 when the name does not exist or has no such records, -1 when no nameserver
   answered. */
static int dns_query(const KResolverConfig *config, const char *name, int type, KResolved *out) {
    /* A domain name is at most 253 characters in text; longer is no name at all. */
    if (strlen(name) > 253) {
        return 0;
    }
    unsigned char query[300];
    size_t size = 12;
    memset(query, 0, 12);
    unsigned id = query_id();
    query[0] = (unsigned char)(id >> 8);
    query[1] = (unsigned char)id;
    query[2] = 0x01; /* recursion desired */
    query[5] = 1;
    const char *at = name;
    while (*at != 0) {
        const char *end = at;
        while (*end != 0 && *end != '.') {
            end++;
        }
        size_t label = (size_t)(end - at);
        if (label == 0 || label > 63 || size + label + 6 > sizeof(query)) {
            return 0;
        }
        query[size++] = (unsigned char)label;
        memcpy(query + size, at, label);
        size += label;
        at = *end == '.' ? end + 1 : end;
    }
    query[size++] = 0;
    query[size++] = 0;
    query[size++] = (unsigned char)type;
    query[size++] = 0;
    query[size++] = 1; /* class IN */

    int answered = 0;
    for (int attempt = 0; attempt < config->attempts; attempt++) {
        for (int index = 0; index < config->server_count; index++) {
            const KNameserver *server = &config->servers[index];
            unsigned char destination[28];
            memset(destination, 0, sizeof(destination));
            unsigned destination_length;
            if (server->family == KT_AF_INET) {
                destination[0] = KT_AF_INET;
                destination[2] = 0;
                destination[3] = 53;
                memcpy(destination + 4, server->address, 4);
                destination_length = 16;
            } else {
                destination[0] = KT_AF_INET6;
                destination[3] = 53;
                memcpy(destination + 8, server->address, 16);
                destination_length = 28;
            }
            int fd = socket(server->family, KT_SOCK_DGRAM | KT_SOCK_CLOEXEC, 0);
            if (fd < 0) {
                continue;
            }
            /* glibc waits at least one second: a zero timeout is not "no timeout". */
            long timeout[2] = {config->timeout > 0 ? config->timeout : 1, 0};
            setsockopt(fd, KT_SOL_SOCKET, KT_SO_RCVTIMEO, timeout, sizeof(timeout));
            if (connect(fd, destination, destination_length) != 0 ||
                send(fd, query, size, 0) != (long)size) {
                close(fd);
                continue;
            }
            unsigned char message[KT_DNS_MESSAGE_BYTES];
            long got;
            do {
                got = recv(fd, message, sizeof(message), 0);
            } while (got >= 12 && read16(message) != id);
            close(fd);
            if (got < 12) {
                continue;
            }
            unsigned code = message[3] & 0x0F;
            if (code == 3) {
                return 0; /* the name does not exist */
            }
            if (code != 0) {
                continue; /* SERVFAIL and the like: try the next server, and report it as a
                             failure to answer if every server does the same */
            }
            answered = 1;
            size_t length = (size_t)got;
            long cursor = skip_name(message, length, 12);
            if (cursor < 0) {
                continue;
            }
            cursor += 4;
            unsigned answers = read16(message + 6);
            int added = 0;
            char target[KT_NAME_BYTES];
            memcpy(target, name, strlen(name) + 1);
            for (unsigned record = 0; record < answers && (size_t)cursor < length; record++) {
                char owner[KT_NAME_BYTES];
                if (!read_name(message, length, (size_t)cursor, owner)) {
                    break;
                }
                cursor = skip_name(message, length, (size_t)cursor);
                if (cursor < 0 || (size_t)cursor + 10 > length) {
                    break;
                }
                unsigned kind = read16(message + cursor);
                unsigned data_length = read16(message + cursor + 8);
                size_t data = (size_t)cursor + 10;
                if (data + data_length > length) {
                    break;
                }
                if (kind == KT_DNS_CNAME && equal_names(owner, target)) {
                    char alias[KT_NAME_BYTES];
                    if (read_name(message, length, data, alias)) {
                        memcpy(target, alias, strlen(alias) + 1);
                    }
                } else if (kind == (unsigned)type && equal_names(owner, target) &&
                           data_length == (kind == KT_DNS_A ? 4u : 16u)) {
                    add_address(out, kind == KT_DNS_A ? KT_AF_INET : KT_AF_INET6, message + data);
                    added = 1;
                }
                cursor = (long)(data + data_length);
            }
            if (added) {
                set_canonical(out, target);
                return 1;
            }
            return 0; /* a name that exists and has no such records */
        }
    }
    return answered ? 0 : -1;
}

static int count_dots(const char *name) {
    int dots = 0;
    for (; *name != 0; name++) {
        dots += *name == '.';
    }
    return dots;
}

/* Resolve `name` through the nameservers, trying the search list as glibc does: a name with at
   least `ndots` dots as it is first, then each search domain, then as it is if not yet tried; a name
   ending in a dot only as it is. 1 found, 0 not found, -1 no nameserver answered. */
static int lookup_dns(const char *name, int family, KResolved *out) {
    KResolverConfig config;
    read_resolver_config(&config);
    char candidate[KT_NAME_BYTES * 2];
    size_t length = strlen(name);
    if (length == 0 || length >= KT_NAME_BYTES) {
        return 0;
    }
    int absolute = name[length - 1] == '.';
    int tried_plain = 0;
    int failed = 0;
    for (int step = 0; step <= config.search_count + 1; step++) {
        const char *query;
        if (absolute) {
            if (step > 0) {
                break;
            }
            memcpy(candidate, name, length);
            candidate[length - 1] = 0;
            query = candidate;
        } else if (step == 0 && count_dots(name) >= config.ndots) {
            query = name;
            tried_plain = 1;
        } else if (step == 0 || step > config.search_count) {
            if (step == 0) {
                continue;
            }
            if (tried_plain) {
                break;
            }
            query = name;
            tried_plain = 1;
        } else {
            const char *domain = config.search[step - 1];
            if (length + 1 + strlen(domain) > 253) {
                continue;
            }
            memcpy(candidate, name, length);
            candidate[length] = '.';
            memcpy(candidate + length + 1, domain, strlen(domain) + 1);
            query = candidate;
        }
        int found = 0;
        if (family != KT_AF_INET6) {
            int answer = dns_query(&config, query, KT_DNS_A, out);
            found |= answer == 1;
            failed |= answer < 0;
        }
        if (family != KT_AF_INET) {
            int answer = dns_query(&config, query, KT_DNS_AAAA, out);
            found |= answer == 1;
            failed |= answer < 0;
        }
        if (found) {
            return 1;
        }
        if (failed) {
            return -1;
        }
    }
    return 0;
}

/* ---- ordering: destinations without a route last, IPv6 before IPv4 ----------------------------- */

static void order_by_route(KResolved *resolved) {
    for (int at = 0; at < resolved->count; at++) {
        KAddress *candidate = &resolved->addresses[at];
        unsigned char destination[28];
        memset(destination, 0, sizeof(destination));
        unsigned length;
        if (candidate->family == KT_AF_INET) {
            destination[0] = KT_AF_INET;
            destination[3] = 9;
            memcpy(destination + 4, candidate->bytes, 4);
            length = 16;
        } else {
            destination[0] = KT_AF_INET6;
            destination[3] = 9;
            memcpy(destination + 8, candidate->bytes, 16);
            length = 28;
        }
        int fd = socket(candidate->family, KT_SOCK_DGRAM | KT_SOCK_CLOEXEC, 0);
        candidate->reachable = fd >= 0 && connect(fd, destination, length) == 0;
        if (fd >= 0) {
            close(fd);
        }
    }
    /* a stable insertion sort on (reachable, IPv6): rule 1 and the precedence of rule 6 */
    for (int at = 1; at < resolved->count; at++) {
        KAddress held = resolved->addresses[at];
        int key = held.reachable * 2 + (held.family == KT_AF_INET6);
        int into = at;
        while (into > 0) {
            KAddress *before = &resolved->addresses[into - 1];
            if (before->reachable * 2 + (before->family == KT_AF_INET6) >= key) {
                break;
            }
            resolved->addresses[into] = *before;
            into--;
        }
        resolved->addresses[into] = held;
    }
}

/* ---- services ---------------------------------------------------------------------------------- */

/* The port of `service` for protocol `protocol_name` ("tcp", "udp"), from /etc/services: 1 found, 0 not. */
static int lookup_service(const char *service, const char *protocol_name, int *port) {
    char *file = (char *)malloc(262144);
    if (file == NULL || read_file("/etc/services", file, 262144) < 0) {
        free(file);
        return 0;
    }
    int found = 0;
    for (const char *line = file; *line != 0; line = next_line(line)) {
        const char *cursor = line;
        char name[64];
        char entry[64];
        if (!next_word(&cursor, name, sizeof(name)) || !next_word(&cursor, entry, sizeof(entry))) {
            continue;
        }
        char *slash = strchr(entry, '/');
        if (slash == NULL || strcmp(slash + 1, protocol_name) != 0) {
            continue;
        }
        *slash = 0;
        int ok;
        long number = parse_number(entry, &ok);
        if (!ok || number > 65535) {
            continue;
        }
        int matches = strcmp(name, service) == 0;
        char alias[64];
        while (!matches && next_word(&cursor, alias, sizeof(alias))) {
            matches = strcmp(alias, service) == 0;
        }
        if (matches) {
            *port = (int)number;
            found = 1;
            break;
        }
    }
    free(file);
    return found;
}

/* ---- the answer -------------------------------------------------------------------------------- */

static KAddrInfo *make_entry(const KAddress *address, int socktype, int protocol, int port,
                             int flags, int v4_mapped) {
    KAddrInfo *entry = (KAddrInfo *)calloc(1, sizeof(KAddrInfo));
    if (entry == NULL) {
        return NULL;
    }
    int family = v4_mapped ? KT_AF_INET6 : address->family;
    unsigned length = family == KT_AF_INET ? 16 : 28;
    unsigned char *socket_address = (unsigned char *)calloc(1, length);
    if (socket_address == NULL) {
        free(entry);
        return NULL;
    }
    socket_address[0] = (unsigned char)family;
    socket_address[2] = (unsigned char)(port >> 8);
    socket_address[3] = (unsigned char)port;
    if (family == KT_AF_INET) {
        memcpy(socket_address + 4, address->bytes, 4);
    } else if (v4_mapped) {
        socket_address[18] = 0xFF;
        socket_address[19] = 0xFF;
        memcpy(socket_address + 20, address->bytes, 4);
    } else {
        memcpy(socket_address + 8, address->bytes, 16);
        memcpy(socket_address + 24, &address->scope, 4);
    }
    entry->flags = flags;
    entry->family = family;
    entry->socktype = socktype;
    entry->protocol = protocol;
    entry->length = length;
    entry->address = socket_address;
    return entry;
}

void freeaddrinfo(KAddrInfo *entry) {
    while (entry != NULL) {
        KAddrInfo *next = entry->next;
        free(entry->address);
        free(entry->canonical);
        free(entry);
        entry = next;
    }
}

int getaddrinfo(const char *node, const char *service, const KAddrInfo *hints, KAddrInfo **result) {
    int flags = 0;
    int family = KT_AF_UNSPEC;
    int socktype = 0;
    int protocol = 0;
    if (hints != NULL) {
        flags = hints->flags;
        family = hints->family;
        socktype = hints->socktype;
        protocol = hints->protocol;
    }
    if ((flags & ~(KT_AI_PASSIVE | KT_AI_CANONNAME | KT_AI_NUMERICHOST | KT_AI_V4MAPPED |
                   KT_AI_ALL | KT_AI_ADDRCONFIG | KT_AI_NUMERICSERV)) != 0 ||
        ((flags & KT_AI_CANONNAME) != 0 && node == NULL)) {
        return KT_EAI_BADFLAGS;
    }
    if (family != KT_AF_UNSPEC && family != KT_AF_INET && family != KT_AF_INET6) {
        return KT_EAI_FAMILY;
    }
    if (socktype != 0 && socktype != KT_SOCK_STREAM && socktype != KT_SOCK_DGRAM &&
        socktype != KT_SOCK_RAW) {
        return KT_EAI_SOCKTYPE;
    }
    if (node == NULL && service == NULL) {
        return KT_EAI_NONAME;
    }

    /* the (socktype, protocol) pairs wanted */
    int types[3];
    int protocols[3];
    int kinds = 0;
    static const int all_types[3] = {KT_SOCK_STREAM, KT_SOCK_DGRAM, KT_SOCK_RAW};
    static const int all_protocols[3] = {KT_IPPROTO_TCP, KT_IPPROTO_UDP, 0};
    for (int at = 0; at < 3; at++) {
        if (socktype != 0 && socktype != all_types[at]) {
            continue;
        }
        if (protocol != 0 && protocol != all_protocols[at]) {
            continue;
        }
        types[kinds] = all_types[at];
        protocols[kinds] = all_protocols[at];
        kinds++;
    }
    if (kinds == 0) {
        return KT_EAI_SOCKTYPE;
    }

    /* the port of each pair */
    int ports[3] = {0, 0, 0};
    if (service != NULL) {
        int ok;
        long number = parse_number(service, &ok);
        if (ok && number <= 65535) {
            for (int at = 0; at < kinds; at++) {
                ports[at] = (int)number;
            }
        } else {
            if ((flags & KT_AI_NUMERICSERV) != 0) {
                return KT_EAI_NONAME;
            }
            int usable = 0;
            for (int at = 0; at < kinds; at++) {
                const char *name = types[at] == KT_SOCK_STREAM ? "tcp"
                                   : types[at] == KT_SOCK_DGRAM ? "udp"
                                                                : NULL;
                int port;
                if (name != NULL && lookup_service(service, name, &port)) {
                    ports[at] = port;
                    usable++;
                } else {
                    ports[at] = -1;
                }
            }
            if (usable == 0) {
                return KT_EAI_SERVICE;
            }
            if (socktype != 0 && ports[0] < 0) {
                return KT_EAI_SERVICE;
            }
            int kept = 0;
            for (int at = 0; at < kinds; at++) {
                if (ports[at] >= 0) {
                    types[kept] = types[at];
                    protocols[kept] = protocols[at];
                    ports[kept] = ports[at];
                    kept++;
                }
            }
            kinds = kept;
        }
    }

    KResolved *resolved = (KResolved *)calloc(1, sizeof(KResolved));
    if (resolved == NULL) {
        return KT_EAI_MEMORY;
    }
    int status = 0;
    int numeric_found = 0;
    if (node == NULL) {
        unsigned char loopback_or_any4[4] = {0, 0, 0, 0};
        unsigned char any6[16] = {0};
        if ((flags & KT_AI_PASSIVE) == 0) {
            loopback_or_any4[0] = 127;
            loopback_or_any4[3] = 1;
            any6[15] = 1;
        }
        if (family != KT_AF_INET6) {
            add_address(resolved, KT_AF_INET, loopback_or_any4);
        }
        if (family != KT_AF_INET) {
            add_address(resolved, KT_AF_INET6, any6);
        }
    } else {
        unsigned char bytes[16];
        unsigned scope = 0;
        if (parse_ipv4_numeric(node, bytes)) {
            if (family == KT_AF_INET6 && (flags & KT_AI_V4MAPPED) == 0) {
                status = KT_EAI_ADDRFAMILY;
            } else {
                add_address(resolved, KT_AF_INET, bytes);
                numeric_found = 1;
            }
        } else if (parse_ipv6_numeric(node, bytes, &scope)) {
            static const unsigned char mapped_prefix[12] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF};
            if (family == KT_AF_INET && memcmp(bytes, mapped_prefix, 12) == 0) {
                add_address(resolved, KT_AF_INET, bytes + 12);
                numeric_found = 1;
            } else if (family == KT_AF_INET) {
                status = KT_EAI_ADDRFAMILY;
            } else {
                add_address(resolved, KT_AF_INET6, bytes);
                resolved->addresses[resolved->count - 1].scope = scope;
                numeric_found = 1;
            }
        } else if ((flags & KT_AI_NUMERICHOST) != 0) {
            status = KT_EAI_NONAME;
        } else {
            int wanted = family == KT_AF_INET6 && (flags & KT_AI_V4MAPPED) != 0 ? KT_AF_UNSPEC : family;
            if (!lookup_hosts(node, wanted, resolved)) {
                int answer = lookup_dns(node, wanted, resolved);
                status = answer > 0 ? 0 : answer == 0 ? KT_EAI_NONAME : KT_EAI_AGAIN;
            }
            if (status == 0 && resolved->count == 0) {
                status = KT_EAI_NONAME;
            }
        }
    }
    if (status != 0) {
        free(resolved);
        return status;
    }

    /* AF_INET6 with AI_V4MAPPED and no IPv6 address: the IPv4 ones, mapped */
    int map = family == KT_AF_INET6 && (flags & KT_AI_V4MAPPED) != 0;
    if (map) {
        int has6 = 0;
        for (int at = 0; at < resolved->count; at++) {
            has6 |= resolved->addresses[at].family == KT_AF_INET6;
        }
        map = !has6 || (flags & KT_AI_ALL) != 0;
    }
    /* A name, or the loopback of no host and no AI_PASSIVE, is ordered by what the host can reach;
       the wildcard addresses of AI_PASSIVE and numeric hosts keep their order. */
    if ((node != NULL && !numeric_found) || (node == NULL && (flags & KT_AI_PASSIVE) == 0)) {
        order_by_route(resolved);
    }

    KAddrInfo *head = NULL;
    KAddrInfo **tail = &head;
    int first = 1;
    for (int at = 0; at < resolved->count; at++) {
        const KAddress *address = &resolved->addresses[at];
        int mapped = map && address->family == KT_AF_INET;
        if (family == KT_AF_INET6 && address->family == KT_AF_INET && !mapped) {
            continue;
        }
        for (int kind = 0; kind < kinds; kind++) {
            KAddrInfo *entry =
                make_entry(address, types[kind], protocols[kind], ports[kind], 0, mapped);
            if (entry == NULL) {
                freeaddrinfo(head);
                free(resolved);
                return KT_EAI_MEMORY;
            }
            if (first && (flags & KT_AI_CANONNAME) != 0) {
                const char *name = resolved->canonical[0] != 0 ? resolved->canonical : node;
                size_t length = strlen(name);
                entry->canonical = (char *)malloc(length + 1);
                if (entry->canonical == NULL) {
                    free(entry->address);
                    free(entry);
                    freeaddrinfo(head);
                    free(resolved);
                    return KT_EAI_MEMORY;
                }
                memcpy(entry->canonical, name, length + 1);
            }
            first = 0;
            *tail = entry;
            tail = &entry->next;
        }
    }
    free(resolved);
    if (head == NULL) {
        return KT_EAI_NONAME;
    }
    *result = head;
    return 0;
}
