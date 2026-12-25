/* `inet_ntop` and `inet_pton` through the POSIX layer, against the text glibc writes and reads for
   IPv4 and IPv6 addresses: dotted decimal, the first longest zero run written `::`, IPv4-mapped
   addresses ending in dotted decimal, the refusals of malformed text, and ENOSPC and
   EAFNOSUPPORT. */
#include "driver_posix.h"

#include <arpa/inet.h>
#include <sys/socket.h>

static void check_text(int family, const unsigned char *address, const char *expected) {
    char text[INET6_ADDRSTRLEN];
    DRIVER_CHECK(inet_ntop(family, address, text, sizeof text) == text &&
                     strcmp(text, expected) == 0,
                 "inet_ntop wrote other text");
}

static void check_parse(int family, const char *text, const unsigned char *expected) {
    unsigned char address[16];
    memset(address, 0xee, sizeof address);
    DRIVER_CHECK(inet_pton(family, text, address) == 1 &&
                     memcmp(address, expected, family == AF_INET ? 4 : 16) == 0,
                 "inet_pton read other bytes");
}

static void check_refused(int family, const char *text) {
    unsigned char address[16];
    DRIVER_CHECK(inet_pton(family, text, address) == 0, "inet_pton accepted malformed text");
}

static void check_version_4(void) {
    const unsigned char loopback[4] = {127, 0, 0, 1};
    const unsigned char broadcast[4] = {255, 255, 255, 255};
    check_text(AF_INET, loopback, "127.0.0.1");
    check_text(AF_INET, broadcast, "255.255.255.255");
    check_parse(AF_INET, "127.0.0.1", loopback);
    check_parse(AF_INET, "255.255.255.255", broadcast);
    check_refused(AF_INET, "256.0.0.1");
    check_refused(AF_INET, "1.2.3");
    check_refused(AF_INET, "1.2.3.4.5");
    check_refused(AF_INET, "01.2.3.4");
    check_refused(AF_INET, "1..2.3");
    check_refused(AF_INET, "1.2.3.4 ");
    check_refused(AF_INET, "");
}

static void check_version_6(void) {
    const unsigned char loopback[16] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1};
    const unsigned char unspecified[16] = {0};
    const unsigned char documentation[16] = {0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0,
                                             0,    0,    0,    0,    0, 0, 0, 1};
    const unsigned char two_runs[16] = {0x20, 0x01, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1};
    const unsigned char tied_runs[16] = {0x20, 0x01, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 3};
    const unsigned char single_zero[16] = {0x20, 0x01, 0, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1};
    const unsigned char mapped[16] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 192, 168, 0, 1};
    const unsigned char trailing_run[16] = {0xfe, 0x80};
    check_text(AF_INET6, loopback, "::1");
    check_text(AF_INET6, unspecified, "::");
    check_text(AF_INET6, documentation, "2001:db8::1");
    check_text(AF_INET6, two_runs, "2001:0:0:1::1");
    check_text(AF_INET6, tied_runs, "2001::1:0:0:2:3");
    check_text(AF_INET6, single_zero, "2001:0:1:1:1:1:1:1");
    check_text(AF_INET6, mapped, "::ffff:192.168.0.1");
    check_text(AF_INET6, trailing_run, "fe80::");
    check_parse(AF_INET6, "::1", loopback);
    check_parse(AF_INET6, "::", unspecified);
    check_parse(AF_INET6, "2001:db8::1", documentation);
    check_parse(AF_INET6, "2001:DB8:0:0:0:0:0:1", documentation);
    check_parse(AF_INET6, "::ffff:192.168.0.1", mapped);
    check_parse(AF_INET6, "fe80::", trailing_run);
    check_refused(AF_INET6, ":::");
    check_refused(AF_INET6, "1::2::3");
    check_refused(AF_INET6, "12345::");
    check_refused(AF_INET6, "1:2:3:4:5:6:7");
    check_refused(AF_INET6, "1:2:3:4:5:6:7:8:9");
    check_refused(AF_INET6, "1:2:3:4:5:6:7::8");
    check_refused(AF_INET6, ":1");
    check_refused(AF_INET6, "1:");
    check_refused(AF_INET6, "g::");
    check_refused(AF_INET6, "::1.2.3");
}

static void check_errors(void) {
    unsigned char address[16] = {127, 0, 0, 1};
    char text[INET6_ADDRSTRLEN];
    errno = 0;
    DRIVER_CHECK(inet_ntop(AF_INET, address, text, 9) == NULL && errno == ENOSPC,
                 "inet_ntop into a short buffer did not fail with ENOSPC");
    DRIVER_CHECK(inet_ntop(AF_INET, address, text, 10) == text, "inet_ntop needs its NUL only");
    errno = 0;
    DRIVER_CHECK(inet_ntop(AF_UNIX, address, text, sizeof text) == NULL && errno == EAFNOSUPPORT,
                 "inet_ntop of another family did not fail with EAFNOSUPPORT");
    errno = 0;
    DRIVER_CHECK(inet_pton(AF_UNIX, "127.0.0.1", address) == -1 && errno == EAFNOSUPPORT,
                 "inet_pton of another family did not fail with EAFNOSUPPORT");
}

void kt_program_entry(void) {
    check_version_4();
    check_version_6();
    check_errors();
    driver_say("OK\n");
}
