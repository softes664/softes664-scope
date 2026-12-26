// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
/*
 * clocks: reads the hardware clocks of Ethernet ports against the system clock, once a second. It
 * only reads: no setting and no clock is changed.
 *
 * Usage: clocks [-n COUNT] IF... | clocks --step
 *   -n COUNT   ends after COUNT readings of each clock; without it, at SIGINT, SIGTERM or SIGHUP
 *   IF         1 to 16 ports, each named once
 *   --step     prints STEP alone, as below, once; needs no port and no right
 *
 * Prints one line per port and reading, all numbers in ns:
 *
 *   NAME SYSTEM OFFSET WIDTH STEP
 *
 * SYSTEM is CLOCK_REALTIME in the middle of the sample, OFFSET the port's clock less SYSTEM, WIDTH
 * the time from the system clock's reading before to the one after the port's clock, and STEP
 * CLOCK_REALTIME less CLOCK_MONOTONIC, which changes only when the system clock is set. A reading
 * is the narrowest of ten samples (PTP_SYS_OFFSET_EXTENDED). The example card_check of scope-file
 * reads these lines.
 *
 * Exit codes: 0 done; 1 a clock could not be read once (the others and the later readings are
 * there) or the output is gone; 2 wrong arguments; 3 a clock cannot be opened, or this is not
 * Linux.
 *
 * Needs the right to read /dev/ptpN of each port.
 */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_PORTS 16
/* IFNAMSIZ - 1 */
#define MAX_NAME 15

struct request {
    int step;   /* --step */
    long count; /* 0: no end */
    int ports;
    char *const *names;
};

/* The command line; returns -1 when it is not of the form above. */
static int parse(int argc, char **argv, struct request *r)
{
    int at = 1;
    r->step = argc == 2 && strcmp(argv[1], "--step") == 0;
    r->count = 0;
    if (r->step) {
        return 0;
    }
    if (argc > 2 && strcmp(argv[1], "-n") == 0) {
        char *end;
        r->count = strtol(argv[2], &end, 10);
        if (*end != '\0' || r->count < 1) {
            return -1;
        }
        at = 3;
    }
    r->ports = argc - at;
    r->names = argv + at;
    if (r->ports < 1 || r->ports > MAX_PORTS) {
        return -1;
    }
    for (int i = 0; i < r->ports; i++) {
        const char *name = r->names[i];
        if (name[0] == '\0' || name[0] == '-' || strchr(name, '/') != NULL ||
            strlen(name) > MAX_NAME) {
            return -1;
        }
        for (int j = 0; j < i; j++) {
            if (strcmp(name, r->names[j]) == 0) {
                return -1;
            }
        }
    }
    return 0;
}

#ifdef __linux__
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <time.h>
#include <unistd.h>

#include <net/if.h>
#include <sys/ioctl.h>
#include <sys/socket.h>

#include <linux/ethtool.h>
#include <linux/ptp_clock.h>
#include <linux/sockios.h>

#define SAMPLES 10

static volatile sig_atomic_t stop_requested;

static void on_signal(int sig)
{
    (void)sig;
    stop_requested = 1;
}

static long long ptp_ns(const struct ptp_clock_time *t)
{
    return (long long)t->sec * 1000000000 + t->nsec;
}

static long long now_ns(clockid_t clock)
{
    struct timespec t;
    clock_gettime(clock, &t);
    return (long long)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* Opens the clock of the port for reading; -1 with a message when it has none or may not. */
static int open_clock(int sock, const char *name)
{
    struct ethtool_ts_info info;
    struct ifreq ifr;
    memset(&info, 0, sizeof info);
    memset(&ifr, 0, sizeof ifr);
    info.cmd = ETHTOOL_GET_TS_INFO;
    snprintf(ifr.ifr_name, sizeof ifr.ifr_name, "%s", name);
    ifr.ifr_data = (void *)&info;
    if (ioctl(sock, SIOCETHTOOL, &ifr) != 0) {
        fprintf(stderr, "clocks: %s: %s\n", name, strerror(errno));
        return -1;
    }
    if (info.phc_index < 0) {
        fprintf(stderr, "clocks: %s has no clock\n", name);
        return -1;
    }
    char path[32];
    snprintf(path, sizeof path, "/dev/ptp%d", (int)info.phc_index);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        fprintf(stderr, "clocks: %s: %s: %s\n", name, path, strerror(errno));
    }
    return fd;
}

/* The system clock less the monotonic one, from the narrowest of a few readings. */
static long long step_ns(void)
{
    long long step = 0, narrowest = -1;
    for (int i = 0; i < SAMPLES; i++) {
        long long before = now_ns(CLOCK_MONOTONIC);
        long long real = now_ns(CLOCK_REALTIME);
        long long width = now_ns(CLOCK_MONOTONIC) - before;
        if (narrowest < 0 || width < narrowest) {
            narrowest = width;
            step = real - before - width / 2;
        }
    }
    return step;
}

/* Reads one clock and prints its line; -1 with a message when no sample could be taken. */
static int read_clock(int fd, const char *name)
{
    struct ptp_sys_offset_extended s;
    memset(&s, 0, sizeof s);
    s.n_samples = SAMPLES;
    if (ioctl(fd, PTP_SYS_OFFSET_EXTENDED, &s) != 0) {
        fprintf(stderr, "clocks: %s: %s\n", name, strerror(errno));
        return -1;
    }
    long long system = 0, offset = 0, narrowest = -1;
    for (int i = 0; i < SAMPLES; i++) {
        long long before = ptp_ns(&s.ts[i][0]);
        long long width = ptp_ns(&s.ts[i][2]) - before;
        if (width >= 0 && (narrowest < 0 || width < narrowest)) {
            narrowest = width;
            system = before + width / 2;
            offset = ptp_ns(&s.ts[i][1]) - system;
        }
    }
    if (narrowest < 0) {
        fprintf(stderr, "clocks: %s: the system clock went back\n", name);
        return -1;
    }
    printf("%s %lld %lld %lld %lld\n", name, system, offset, narrowest, step_ns());
    return 0;
}

static int run(const struct request *r)
{
    int fds[MAX_PORTS];
    int code = 0;
    if (r->step) {
        printf("%lld\n", step_ns());
        return fflush(stdout) == 0 ? 0 : 1;
    }
    int sock = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
    if (sock < 0) {
        perror("clocks: socket");
        return 3;
    }
    for (int i = 0; i < r->ports; i++) {
        fds[i] = open_clock(sock, r->names[i]);
        if (fds[i] < 0) {
            return 3;
        }
    }
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_signal;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGHUP, &sa, NULL);
    struct timespec next;
    clock_gettime(CLOCK_MONOTONIC, &next);
    for (long n = 0; !stop_requested && (r->count == 0 || n < r->count); n++) {
        if (n > 0) {
            next.tv_sec++;
            if (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &next, NULL) != 0) {
                continue; /* a signal: the loop looks */
            }
        }
        for (int i = 0; i < r->ports; i++) {
            if (read_clock(fds[i], r->names[i]) != 0) {
                code = 1;
            }
        }
        /* A script reads along. */
        if (fflush(stdout) != 0) {
            perror("clocks: output");
            return 1;
        }
    }
    return code;
}
#else
static int run(const struct request *r)
{
    (void)r;
    fprintf(stderr, "clocks: the clocks can be read on Linux only\n");
    return 3;
}
#endif

int main(int argc, char **argv)
{
    struct request r;
    if (parse(argc, argv, &r) != 0) {
        fprintf(stderr, "usage: clocks [-n COUNT] IF... (at most %d, each once) | clocks --step\n",
                MAX_PORTS);
        return 2;
    }
    return run(&r);
}
