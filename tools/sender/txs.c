// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
/*
 * txs: sends a schedule file out of one Ethernet port, each frame at its hardware launch time.
 *
 * Usage:
 *   txs --tai-offset
 *       prints CLOCK_TAI - CLOCK_REALTIME in whole seconds (0 when the kernel's TAI offset is
 *       unset).
 *   txs --set-tai-offset SECONDS
 *       sets the kernel's TAI offset (0 to 100000): CLOCK_TAI moves, CLOCK_REALTIME does not.
 *   txs --clock-rate
 *       prints the rate of the system clock as the kernel has it, two numbers: the tick (us) and
 *       the frequency (2^-16 ppm).
 *   txs --set-clock-rate TICK FREQUENCY
 *       sets both, as --clock-rate prints them.
 *   txs --drop-slew
 *       makes the kernel drop what it has yet to slew out of an offset that a time service gave it;
 *       the rate stays.
 *   txs IF FILE T0_TAI_NS LOG
 *       sends the frames of FILE (schedule file version 1, docs/fault-scenarios.md) out of IF;
 *       frame k leaves at T0_TAI_NS + its planned time (CLOCK_TAI, ns). Writes one line per frame
 *       to LOG, `index planned_tai_ns stamp`, where stamp is the port's hardware TX stamp in ns,
 *       `-` when none came or the frame was not sent, or `nofcs` when the port cannot send a frame
 *       with its own FCS; prints one summary line on stdout.
 *
 * Launch times go through SO_TXTIME to the ETF qdisc of the port's queue for priority TXS_PRIORITY
 * (tools/sender/setup.sh sets the qdiscs up and makes the port clock TAI). A frame whose flags say
 * it ends with its own FCS goes out of a second socket with SO_NOFCS. The port's hardware TX
 * stamping is turned on for the run and its old setting put back at exit, also on SIGINT, SIGTERM
 * and SIGHUP; when it is on already, txs changes nothing on the port. A reader of stdout or stderr
 * that is gone (a dropped ssh) does not end it.
 *
 * Exit codes: 0 every frame handed over and none dropped by the qdisc; 1 a frame not sent or
 * dropped, or the run stopped by a signal; 2 wrong arguments, a bad schedule file, a T0 in the
 * past, or a LOG that cannot be written (nothing sent); 3 the port or a socket cannot be set up;
 * 4 the port refuses hardware TX stamping (nothing sent).
 *
 * Linux only (AF_PACKET, SO_TXTIME, SO_TIMESTAMPING, SIOCSHWTSTAMP); run as root.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <inttypes.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include <net/if.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/timex.h>

#include <linux/errqueue.h>
#include <linux/if_packet.h>
#include <linux/net_tstamp.h>
#include <linux/sockios.h>

#include "sch.h"

/* Socket priority of every frame; setup.sh maps it to the queue that has the ETF qdisc. */
#define TXS_PRIORITY 3
/* How long before its launch time a frame is handed to the kernel. */
#define TXS_LEAD_NS 20000000ull
/* etf_delta_ns in setup.sh must match: a frame handed over later than this before launch counts as
 * late. */
#define TXS_ETF_DELTA_NS 500000ull
/* How long after the last launch time the TX stamps are still collected. */
#define TXS_DRAIN_NS 1000000000ull
/* Send errors printed one by one; the rest only counted. */
#define TXS_ERRORS_SHOWN 10

#define NS_PER_S 1000000000ull

/* The largest TAI offset the kernel takes; it ignores a larger one without an error. */
#define TXS_MAX_TAI_OFFSET 100000
/* The largest frequency the kernel takes, 500 ppm; it cuts a larger one without an error. */
#define TXS_MAX_FREQUENCY (500L << 16)

enum frame_state { FRAME_NOT_SENT = 0, FRAME_SENT, FRAME_NOFCS };

/* One sending socket and the record index of each frame it handed over, by OPT_ID. */
struct txs_sock {
    int fd;
    uint32_t next_id;
    size_t *ids; /* SIZE_MAX: an id the kernel took for a frame it then dropped */
};

/* The run: the schedule, the sockets and what happened to each frame. */
struct txs_run {
    const char *ifname;
    int ifindex;
    struct sch_file sch;
    uint64_t t0;
    struct txs_sock sock[2]; /* 0: the port adds the FCS; 1: SO_NOFCS */
    uint8_t *state;
    uint64_t *stamp; /* 0: no stamp */
    uint64_t sent, send_errors, nofcs, late, missed, invalid, worst_wakeup_ns;
};

static volatile sig_atomic_t stop_requested;

static void on_signal(int sig)
{
    (void)sig;
    stop_requested = 1;
}

static uint64_t ts_ns(const struct timespec *t)
{
    return (uint64_t)t->tv_sec * NS_PER_S + (uint64_t)t->tv_nsec;
}

static uint64_t tai_now(void)
{
    struct timespec t;
    clock_gettime(CLOCK_TAI, &t);
    return ts_ns(&t);
}

static int print_tai_offset(void)
{
    struct timespec tai, real;
    if (clock_gettime(CLOCK_TAI, &tai) != 0 || clock_gettime(CLOCK_REALTIME, &real) != 0) {
        perror("txs: clock_gettime");
        return 3;
    }
    int64_t d = (int64_t)(tai.tv_sec - real.tv_sec) * (int64_t)NS_PER_S +
                (int64_t)(tai.tv_nsec - real.tv_nsec);
    int64_t half = (int64_t)NS_PER_S / 2;
    int64_t s = d >= 0 ? (d + half) / (int64_t)NS_PER_S : -((-d + half) / (int64_t)NS_PER_S);
    printf("%" PRId64 "\n", s);
    return 0;
}

static int set_tai_offset(const char *text)
{
    uint64_t seconds;
    if (sch_parse_ns(text, &seconds) != 0 || seconds > TXS_MAX_TAI_OFFSET) {
        fprintf(stderr, "txs: %s is not an offset in s\n", text);
        return 2;
    }
    struct timex t;
    memset(&t, 0, sizeof t);
    t.modes = ADJ_TAI;
    t.constant = (long)seconds;
    if (adjtimex(&t) < 0) {
        perror("txs: adjtimex");
        return 3;
    }
    return 0;
}

static int print_clock_rate(void)
{
    struct timex t;
    memset(&t, 0, sizeof t);
    if (adjtimex(&t) < 0) {
        perror("txs: adjtimex");
        return 3;
    }
    printf("%ld %ld\n", (long)t.tick, (long)t.freq);
    return 0;
}

/* Reads a decimal number with its sign; -1 when `text` is none. */
static int parse_long(const char *text, long *value)
{
    char *end;
    errno = 0;
    *value = strtol(text, &end, 10);
    return errno == 0 && end != text && *end == '\0' ? 0 : -1;
}

static int set_clock_rate(const char *tick_text, const char *frequency_text)
{
    long tick, frequency;
    /* The kernel refuses a tick that is more than 10 % off. */
    long hz = sysconf(_SC_CLK_TCK);
    if (parse_long(tick_text, &tick) != 0 || parse_long(frequency_text, &frequency) != 0 ||
        hz <= 0 || tick < 900000 / hz || tick > 1100000 / hz || frequency > TXS_MAX_FREQUENCY ||
        frequency < -TXS_MAX_FREQUENCY) {
        fprintf(stderr, "txs: %s %s is not a rate of the system clock\n", tick_text,
                frequency_text);
        return 2;
    }
    struct timex t;
    memset(&t, 0, sizeof t);
    t.modes = ADJ_TICK | ADJ_FREQUENCY;
    t.tick = tick;
    t.freq = frequency;
    if (adjtimex(&t) < 0) {
        perror("txs: adjtimex");
        return 3;
    }
    return 0;
}

/* An offset of 0 replaces the rest of the last one and leaves the frequency (ntp_update_offset in
 * kernel/time/ntp.c). The kernel takes it only while its PLL is on, as systemd-timesyncd leaves
 * it. */
static int drop_slew(void)
{
    struct timex t;
    memset(&t, 0, sizeof t);
    t.modes = ADJ_OFFSET;
    if (adjtimex(&t) < 0) {
        perror("txs: adjtimex");
        return 3;
    }
    if (t.offset != 0) {
        fprintf(stderr, "txs: the kernel still slews the system clock by %ld %s\n", (long)t.offset,
                (t.status & STA_NANO) != 0 ? "ns" : "us");
    }
    return 0;
}

/* Port hardware time stamping: get (SIOCGHWTSTAMP) or set (SIOCSHWTSTAMP) its configuration. */
static int hwts(int fd, const char *ifname, unsigned long req, struct hwtstamp_config *c)
{
    struct ifreq ifr;
    memset(&ifr, 0, sizeof ifr);
    snprintf(ifr.ifr_name, sizeof ifr.ifr_name, "%s", ifname);
    ifr.ifr_data = (void *)c;
    return ioctl(fd, req, &ifr);
}

/* Turns TX stamping on, keeping the receive filter; `old` gets the setting to put back. When it is
 * on already the port is left alone, then and at the end: a change of its setting could disturb a
 * recording beside this run. */
static int hwts_on(int fd, const char *ifname, struct hwtstamp_config *old)
{
    memset(old, 0, sizeof *old);
    if (hwts(fd, ifname, SIOCGHWTSTAMP, old) != 0) {
        fprintf(stderr, "txs: %s: cannot read its hardware stamping: %s\n", ifname,
                strerror(errno));
        return -1;
    }
    if (old->tx_type == HWTSTAMP_TX_ON) {
        return 0;
    }
    struct hwtstamp_config on = *old;
    on.tx_type = HWTSTAMP_TX_ON;
    int set = hwts(fd, ifname, SIOCSHWTSTAMP, &on);
    if (set != 0 || on.tx_type != HWTSTAMP_TX_ON) {
        fprintf(stderr, "txs: %s: refuses hardware TX stamping%s%s\n", ifname,
                set != 0 ? ": " : "", set != 0 ? strerror(errno) : "");
        struct hwtstamp_config back = *old;
        hwts(fd, ifname, SIOCSHWTSTAMP, &back);
        return -1;
    }
    return 0;
}

static int set_opt(int fd, const char *ifname, int level, int name, const char *what,
                   const void *v, socklen_t len)
{
    if (setsockopt(fd, level, name, v, len) != 0) {
        fprintf(stderr, "txs: %s: setsockopt %s: %s\n", ifname, what, strerror(errno));
        return -1;
    }
    return 0;
}

/* Opens a sending socket on the port: priority, launch times with error reports, hardware TX
 * stamps with ids; with `own_fcs` it sends frames as given, without adding an FCS. */
static int open_sock(const struct txs_run *r, int own_fcs)
{
    int fd = socket(AF_PACKET, SOCK_RAW, 0);
    if (fd < 0) {
        fprintf(stderr, "txs: %s: packet socket: %s\n", r->ifname, strerror(errno));
        return -1;
    }
    struct sockaddr_ll at;
    memset(&at, 0, sizeof at);
    at.sll_family = AF_PACKET;
    at.sll_ifindex = r->ifindex;
    int prio = TXS_PRIORITY;
    struct sock_txtime txtime = {.clockid = CLOCK_TAI, .flags = SOF_TXTIME_REPORT_ERRORS};
    int stamping = SOF_TIMESTAMPING_TX_HARDWARE | SOF_TIMESTAMPING_RAW_HARDWARE |
                   SOF_TIMESTAMPING_OPT_ID | SOF_TIMESTAMPING_OPT_TSONLY;
    int one = 1;
    const char *n = r->ifname;
    if (bind(fd, (struct sockaddr *)&at, sizeof at) != 0) {
        fprintf(stderr, "txs: %s: bind: %s\n", n, strerror(errno));
    } else if (set_opt(fd, n, SOL_SOCKET, SO_PRIORITY, "SO_PRIORITY", &prio, sizeof prio) == 0 &&
               set_opt(fd, n, SOL_SOCKET, SO_TXTIME, "SO_TXTIME", &txtime, sizeof txtime) == 0 &&
               set_opt(fd, n, SOL_SOCKET, SO_TIMESTAMPING, "SO_TIMESTAMPING", &stamping,
                       sizeof stamping) == 0 &&
               (!own_fcs ||
                set_opt(fd, n, SOL_SOCKET, SO_NOFCS, "SO_NOFCS", &one, sizeof one) == 0)) {
        return fd;
    }
    close(fd);
    return -1;
}

/* Takes one message off a socket's error queue; returns 0 when the queue is empty. */
static int take_error(struct txs_run *r, struct txs_sock *s)
{
    char data[64];
    char control[512];
    struct iovec iov = {.iov_base = data, .iov_len = sizeof data};
    struct msghdr msg;
    memset(&msg, 0, sizeof msg);
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control;
    msg.msg_controllen = sizeof control;
    if (recvmsg(s->fd, &msg, MSG_ERRQUEUE | MSG_DONTWAIT) < 0) {
        return errno == EINTR;
    }
    const struct sock_extended_err *ee = NULL;
    const struct scm_timestamping *ts = NULL;
    for (struct cmsghdr *c = CMSG_FIRSTHDR(&msg); c != NULL; c = CMSG_NXTHDR(&msg, c)) {
        if (c->cmsg_level == SOL_SOCKET && c->cmsg_type == SCM_TIMESTAMPING) {
            ts = (const struct scm_timestamping *)CMSG_DATA(c);
        } else if (c->cmsg_level == SOL_PACKET && c->cmsg_type == PACKET_TX_TIMESTAMP) {
            ee = (const struct sock_extended_err *)CMSG_DATA(c);
        }
    }
    if (ee == NULL) {
        return 1;
    }
    if (ee->ee_origin == SO_EE_ORIGIN_TXTIME) {
        if (ee->ee_code == SO_EE_CODE_TXTIME_MISSED) {
            r->missed++;
        } else {
            r->invalid++;
        }
    } else if (ee->ee_origin == SO_EE_ORIGIN_TIMESTAMPING && ts != NULL &&
               ee->ee_data < s->next_id && s->ids[ee->ee_data] != SIZE_MAX) {
        uint64_t stamp = ts_ns(&ts->ts[2]);
        if (stamp != 0) {
            r->stamp[s->ids[ee->ee_data]] = stamp;
        }
    }
    return 1;
}

static void drain(struct txs_run *r)
{
    for (int k = 0; k < 2; k++) {
        if (r->sock[k].fd >= 0) {
            while (take_error(r, &r->sock[k])) {
            }
        }
    }
}

/* Hands frame `i` to the kernel with its launch time. */
static void send_frame(struct txs_run *r, size_t i, uint64_t launch)
{
    const struct sch_record *rec = &r->sch.records[i];
    int own = (rec->flags & SCH_FLAG_OWN_FCS) != 0;
    struct txs_sock *s = &r->sock[own];
    struct sockaddr_ll to;
    memset(&to, 0, sizeof to);
    to.sll_family = AF_PACKET;
    to.sll_ifindex = r->ifindex;
    to.sll_halen = 6;
    if (rec->len >= 14) {
        memcpy(to.sll_addr, rec->bytes, 6);
        memcpy(&to.sll_protocol, rec->bytes + 12, 2);
    }
    union {
        char buf[CMSG_SPACE(sizeof(uint64_t))];
        struct cmsghdr align;
    } control;
    memset(&control, 0, sizeof control);
    struct iovec iov = {.iov_base = (void *)rec->bytes, .iov_len = rec->len};
    struct msghdr msg;
    memset(&msg, 0, sizeof msg);
    msg.msg_name = &to;
    msg.msg_namelen = sizeof to;
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.buf;
    msg.msg_controllen = sizeof control.buf;
    struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
    c->cmsg_level = SOL_SOCKET;
    c->cmsg_type = SCM_TXTIME;
    c->cmsg_len = CMSG_LEN(sizeof(uint64_t));
    memcpy(CMSG_DATA(c), &launch, sizeof launch);
    if (sendmsg(s->fd, &msg, 0) < 0) {
        int err = errno;
        if (own && err == EPROTONOSUPPORT) {
            r->state[i] = FRAME_NOFCS;
            r->nofcs++;
            return;
        }
        if (r->send_errors++ < TXS_ERRORS_SHOWN) {
            fprintf(stderr, "txs: %s: frame %zu: %s\n", r->ifname, i, strerror(err));
        }
        /* A qdisc drop (ENOBUFS) comes after the kernel gave the frame its stamp id. */
        if (err == ENOBUFS) {
            s->ids[s->next_id++] = SIZE_MAX;
        }
        return;
    }
    s->ids[s->next_id++] = i;
    r->state[i] = FRAME_SENT;
    r->sent++;
    if (tai_now() + TXS_ETF_DELTA_NS > launch) {
        r->late++;
    }
}

/* Sleeps on CLOCK_TAI until `when`; returns -1 when a signal asked to stop. */
static int sleep_until(struct txs_run *r, uint64_t when)
{
    struct timespec t = {.tv_sec = (time_t)(when / NS_PER_S), .tv_nsec = (long)(when % NS_PER_S)};
    while (clock_nanosleep(CLOCK_TAI, TIMER_ABSTIME, &t, NULL) == EINTR) {
        if (stop_requested) {
            return -1;
        }
    }
    uint64_t woke = tai_now();
    if (woke > when && woke - when > r->worst_wakeup_ns) {
        r->worst_wakeup_ns = woke - when;
    }
    return stop_requested ? -1 : 0;
}

/* Sends every frame, then collects TX stamps until TXS_DRAIN_NS after the last launch time. */
static void run_schedule(struct txs_run *r)
{
    for (size_t i = 0; i < r->sch.count && !stop_requested; i++) {
        uint64_t launch = r->t0 + r->sch.records[i].planned_ns;
        uint64_t wake = launch - TXS_LEAD_NS;
        drain(r);
        if (tai_now() < wake && sleep_until(r, wake) != 0) {
            break;
        }
        send_frame(r, i, launch);
    }
    uint64_t last = r->sch.count > 0 ? r->sch.records[r->sch.count - 1].planned_ns : 0;
    uint64_t until = r->t0 + last + TXS_DRAIN_NS;
    struct pollfd fds[2];
    nfds_t nfds = 0;
    for (int k = 0; k < 2; k++) {
        if (r->sock[k].fd >= 0) {
            fds[nfds].fd = r->sock[k].fd;
            fds[nfds].events = 0;
            nfds++;
        }
    }
    for (uint64_t now = tai_now(); now < until && !stop_requested; now = tai_now()) {
        uint64_t ms = (until - now) / 1000000u + 1;
        if (poll(fds, nfds, ms > 100 ? 100 : (int)ms) > 0) {
            drain(r);
        }
    }
    drain(r);
}

/* Writes the per-frame log; returns the number of sent frames without a stamp. */
static uint64_t write_log(const struct txs_run *r, FILE *log)
{
    uint64_t no_stamp = 0;
    for (size_t i = 0; i < r->sch.count; i++) {
        fprintf(log, "%zu %" PRIu64 " ", i, r->t0 + r->sch.records[i].planned_ns);
        if (r->state[i] == FRAME_NOFCS) {
            fputs("nofcs\n", log);
        } else if (r->stamp[i] != 0) {
            fprintf(log, "%" PRIu64 "\n", r->stamp[i]);
        } else {
            no_stamp += r->state[i] == FRAME_SENT;
            fputs("-\n", log);
        }
    }
    return no_stamp;
}

/* Checks FILE, T0 and LOG; fills `r`. Returns 0, or the exit code. */
static int prepare(struct txs_run *r, char **argv, FILE **log)
{
    size_t at = 0;
    enum sch_error e = sch_load(argv[2], &r->sch, &at);
    if (e != SCH_OK) {
        sch_print_error(stderr, "txs", argv[2], e, at);
        return 2;
    }
    if (sch_parse_ns(argv[3], &r->t0) != 0 || r->t0 == 0 ||
        r->t0 > sch_latest_t0(&r->sch, TXS_DRAIN_NS)) {
        fprintf(stderr, "txs: T0_TAI_NS %s is not a time in ns\n", argv[3]);
        return 2;
    }
    uint64_t first = r->sch.count > 0 ? r->t0 + r->sch.records[0].planned_ns : r->t0;
    if (first <= tai_now()) {
        fprintf(stderr, "txs: T0_TAI_NS %s: the first frame's launch time has passed\n", argv[3]);
        return 2;
    }
    r->state = calloc(r->sch.count + 1, 1);
    r->stamp = calloc(r->sch.count + 1, sizeof *r->stamp);
    r->sock[0].ids = calloc(r->sch.count + 1, sizeof(size_t));
    r->sock[1].ids = calloc(r->sch.count + 1, sizeof(size_t));
    if (!r->state || !r->stamp || !r->sock[0].ids || !r->sock[1].ids) {
        fprintf(stderr, "txs: out of memory\n");
        return 2;
    }
    *log = fopen(argv[4], "w");
    if (*log == NULL) {
        fprintf(stderr, "txs: %s: %s\n", argv[4], strerror(errno));
        return 2;
    }
    return 0;
}

/* Opens the sockets the schedule needs; returns 0, or the exit code. */
static int open_port(struct txs_run *r)
{
    r->ifindex = (int)if_nametoindex(r->ifname);
    if (r->ifindex == 0) {
        fprintf(stderr, "txs: %s: no such interface\n", r->ifname);
        return 3;
    }
    int own_fcs = 0;
    for (size_t i = 0; i < r->sch.count; i++) {
        own_fcs |= (r->sch.records[i].flags & SCH_FLAG_OWN_FCS) != 0;
    }
    r->sock[0].fd = open_sock(r, 0);
    if (r->sock[0].fd < 0 || (own_fcs && (r->sock[1].fd = open_sock(r, 1)) < 0)) {
        return 3;
    }
    return 0;
}

/* Best effort: no page faults and a real-time priority while sending. */
static void realtime(void)
{
    if (mlockall(MCL_CURRENT | MCL_FUTURE) != 0) {
        fprintf(stderr, "txs: mlockall: %s (going on)\n", strerror(errno));
    }
    struct sched_param p = {.sched_priority = 50};
    if (sched_setscheduler(0, SCHED_FIFO, &p) != 0) {
        fprintf(stderr, "txs: SCHED_FIFO: %s (going on)\n", strerror(errno));
    }
}

static void catch_signals(void)
{
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = on_signal;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGINT, &sa, NULL);
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGHUP, &sa, NULL);
}

static int send_file(char **argv)
{
    struct txs_run r;
    memset(&r, 0, sizeof r);
    r.ifname = argv[1];
    r.sock[0].fd = -1;
    r.sock[1].fd = -1;
    FILE *log = NULL;
    int code = prepare(&r, argv, &log);
    if (code == 0) {
        code = open_port(&r);
    }
    struct hwtstamp_config old;
    memset(&old, 0, sizeof old);
    /* Before the stamping changes: a signal in between would leave it changed. */
    catch_signals();
    if (code == 0 && hwts_on(r.sock[0].fd, r.ifname, &old) != 0) {
        code = 4;
    }
    if (code == 0) {
        realtime();
        run_schedule(&r);
        if (old.tx_type != HWTSTAMP_TX_ON &&
            hwts(r.sock[0].fd, r.ifname, SIOCSHWTSTAMP, &old) != 0) {
            fprintf(stderr, "txs: %s: its hardware stamping setting could not be put back: %s\n",
                    r.ifname, strerror(errno));
        }
        uint64_t no_stamp = write_log(&r, log);
        printf("txs %s: frames=%zu sent=%" PRIu64 " send_errors=%" PRIu64 " late=%" PRIu64
               " dropped_missed=%" PRIu64 " dropped_invalid=%" PRIu64 " worst_wakeup_ns=%" PRIu64
               " no_stamp=%" PRIu64 " own_fcs_unsupported=%" PRIu64 "%s\n",
               r.ifname, r.sch.count, r.sent, r.send_errors, r.late, r.missed, r.invalid,
               r.worst_wakeup_ns, no_stamp, r.nofcs, stop_requested ? " stopped" : "");
        int clean = r.sent == r.sch.count && r.missed == 0 && r.invalid == 0;
        code = clean && !stop_requested ? 0 : 1;
    }
    if (log != NULL && fclose(log) != 0) {
        fprintf(stderr, "txs: %s: %s\n", argv[4], strerror(errno));
        code = code == 0 ? 1 : code;
    }
    for (int k = 0; k < 2; k++) {
        if (r.sock[k].fd >= 0) {
            close(r.sock[k].fd);
        }
        free(r.sock[k].ids);
    }
    free(r.state);
    free(r.stamp);
    sch_free(&r.sch);
    return code;
}

int main(int argc, char **argv)
{
    /* A message nobody reads must not end the run before the port's stamping is put back. */
    signal(SIGPIPE, SIG_IGN);
    if (argc == 2 && strcmp(argv[1], "--tai-offset") == 0) {
        return print_tai_offset();
    }
    if (argc == 3 && strcmp(argv[1], "--set-tai-offset") == 0) {
        return set_tai_offset(argv[2]);
    }
    if (argc == 2 && strcmp(argv[1], "--clock-rate") == 0) {
        return print_clock_rate();
    }
    if (argc == 4 && strcmp(argv[1], "--set-clock-rate") == 0) {
        return set_clock_rate(argv[2], argv[3]);
    }
    if (argc == 2 && strcmp(argv[1], "--drop-slew") == 0) {
        return drop_slew();
    }
    if (argc != 5) {
        fprintf(stderr, "usage: txs --tai-offset | txs --set-tai-offset SECONDS |"
                        " txs --clock-rate | txs --set-clock-rate TICK FREQUENCY |"
                        " txs --drop-slew |"
                        " txs IF FILE T0_TAI_NS LOG\n");
        return 2;
    }
    return send_file(argv);
}
