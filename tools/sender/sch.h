// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
/*
 * Reader of a schedule file, format version 1 (docs/fault-scenarios.md, "Schedule file").
 *
 * Portable C11, no system headers beyond the standard library, so that it builds and is tested
 * on any host; the sender program (txs.c) and the test driver (sch_check.c) both use it.
 *
 * Usage: sch_load(path, &file, &at) reads the whole file; on SCH_OK the records point into
 * file.data and stay valid until sch_free(&file). On an error, nothing is to be freed and `at`
 * holds the index of the record at fault (records only).
 */
#ifndef SCOPE_SENDER_SCH_H
#define SCOPE_SENDER_SCH_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

/* Bit 0 of a record's flags: the bytes end with their own FCS. */
#define SCH_FLAG_OWN_FCS 0x01u

/* What can go wrong reading a schedule file. */
enum sch_error {
    SCH_OK = 0,
    SCH_ERR_IO,        /* the file cannot be opened or read */
    SCH_ERR_NOMEM,     /* out of memory */
    SCH_ERR_HEADER,    /* shorter than the 12-byte header */
    SCH_ERR_MAGIC,     /* the first 8 bytes are not SCOPESCH */
    SCH_ERR_VERSION,   /* a format version other than 1 */
    SCH_ERR_NETWORK,   /* a network other than 0 (A) or 1 (B) */
    SCH_ERR_TRUNCATED, /* a record ends past the end of the file */
    SCH_ERR_LENGTH     /* a record of length 0 */
};

/* One frame of the schedule. */
struct sch_record {
    uint64_t planned_ns;  /* planned start of the frame, ns from T0 */
    uint16_t len;         /* number of bytes */
    uint8_t flags;        /* SCH_FLAG_OWN_FCS or 0 */
    const uint8_t *bytes; /* the frame from the destination MAC on */
};

/* A whole schedule file. */
struct sch_file {
    uint16_t network;           /* 0 A, 1 B */
    size_t count;               /* number of records */
    struct sch_record *records; /* in file order */
    uint8_t *data;              /* the file's bytes, owned */
};

/* Reads and parses the file at `path` into `out`, which then owns the file's bytes. On an error
 * `*at` gets the index of the faulty record. */
enum sch_error sch_load(const char *path, struct sch_file *out, size_t *at);

/* The largest T0 with which no frame's launch time plus `after_ns` passes UINT64_MAX; 0 when there
 * is none. */
uint64_t sch_latest_t0(const struct sch_file *f, uint64_t after_ns);

/* Reads a time in ns from `s`, plain decimal digits that fit 64 bits: no sign, no space. Returns 0,
 * or -1 for anything else. */
int sch_parse_ns(const char *s, uint64_t *ns);

/* Frees what sch_load gave; safe on a zeroed or already freed file. */
void sch_free(struct sch_file *f);

/* Prints `PROGRAM: PATH: what e means` on `to`, with the record index `at` when e is about one. */
void sch_print_error(FILE *to, const char *program, const char *path, enum sch_error e, size_t at);

#endif
