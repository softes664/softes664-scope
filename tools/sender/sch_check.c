// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
/*
 * Test driver of the schedule file reader (sch.c); not deployed to the sender.
 *
 * Usage: sch_check FILE [AFTER_NS]
 * Prints one line `network=A|B records=N first_ns=T last_ns=T` (`-` for the times of an empty
 * schedule), then per record `INDEX PLANNED_NS LENGTH FLAGS BYTES` (the bytes in hex), and exits
 * 0; with AFTER_NS prints only `latest_t0=T` (sch_latest_t0). On an error of the file, or an
 * AFTER_NS that is not a time (sch_parse_ns), prints it on stderr and exits 2.
 */
#include <inttypes.h>
#include <stdio.h>

#include "sch.h"

int main(int argc, char **argv)
{
    if (argc != 2 && argc != 3) {
        fprintf(stderr, "usage: sch_check FILE [AFTER_NS]\n");
        return 2;
    }
    uint64_t after = 0;
    if (argc == 3 && sch_parse_ns(argv[2], &after) != 0) {
        fprintf(stderr, "sch_check: AFTER_NS %s is not a time in ns\n", argv[2]);
        return 2;
    }
    struct sch_file f;
    size_t at = 0;
    enum sch_error e = sch_load(argv[1], &f, &at);
    if (e != SCH_OK) {
        sch_print_error(stderr, "sch_check", argv[1], e, at);
        return 2;
    }
    if (argc == 3) {
        printf("latest_t0=%" PRIu64 "\n", sch_latest_t0(&f, after));
        sch_free(&f);
        return 0;
    }
    printf("network=%c records=%zu ", f.network == 0 ? 'A' : 'B', f.count);
    if (f.count == 0) {
        printf("first_ns=- last_ns=-\n");
    } else {
        printf("first_ns=%" PRIu64 " last_ns=%" PRIu64 "\n", f.records[0].planned_ns,
               f.records[f.count - 1].planned_ns);
    }
    for (size_t i = 0; i < f.count; i++) {
        const struct sch_record *r = &f.records[i];
        printf("%zu %" PRIu64 " %u %u ", i, r->planned_ns, r->len, r->flags);
        for (size_t k = 0; k < r->len; k++) {
            printf("%02x", r->bytes[k]);
        }
        putchar('\n');
    }
    sch_free(&f);
    return 0;
}
