// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
/* Reader of a schedule file, format version 1; see sch.h. */
#include "sch.h"

#include <stdlib.h>
#include <string.h>

#define SCH_HEADER_LEN 12u
#define SCH_RECORD_HEAD_LEN 11u

static uint16_t le16(const uint8_t *p)
{
    return (uint16_t)(p[0] | (p[1] << 8));
}

static uint64_t le64(const uint8_t *p)
{
    uint64_t v = 0;
    for (int i = 7; i >= 0; i--) {
        v = (v << 8) | p[i];
    }
    return v;
}

/* Walks the records after the header; fills `records` when it is not NULL. Returns the count in
 * `*count`, or the error and the faulty record's index in `*at`. */
static enum sch_error walk(const uint8_t *buf, size_t len, struct sch_record *records,
                           size_t *count, size_t *at)
{
    size_t pos = SCH_HEADER_LEN;
    size_t n = 0;
    while (pos < len) {
        *at = n;
        if (len - pos < SCH_RECORD_HEAD_LEN) {
            return SCH_ERR_TRUNCATED;
        }
        uint16_t flen = le16(buf + pos + 8);
        if (flen == 0) {
            return SCH_ERR_LENGTH;
        }
        if (len - pos - SCH_RECORD_HEAD_LEN < flen) {
            return SCH_ERR_TRUNCATED;
        }
        if (records != NULL) {
            records[n].planned_ns = le64(buf + pos);
            records[n].len = flen;
            records[n].flags = buf[pos + 10];
            records[n].bytes = buf + pos + SCH_RECORD_HEAD_LEN;
        }
        pos += SCH_RECORD_HEAD_LEN + flen;
        n++;
    }
    *count = n;
    return SCH_OK;
}

/* Parses `len` bytes at `buf` into `out`, whose records point into `buf`; `*at` gets the index of
 * the faulty record. Does not take ownership of `buf`. */
static enum sch_error sch_parse(const uint8_t *buf, size_t len, struct sch_file *out, size_t *at)
{
    memset(out, 0, sizeof *out);
    if (len < SCH_HEADER_LEN) {
        return SCH_ERR_HEADER;
    }
    if (memcmp(buf, "SCOPESCH", 8) != 0) {
        return SCH_ERR_MAGIC;
    }
    if (le16(buf + 8) != 1) {
        return SCH_ERR_VERSION;
    }
    uint16_t network = le16(buf + 10);
    if (network > 1) {
        return SCH_ERR_NETWORK;
    }
    size_t count = 0;
    enum sch_error e = walk(buf, len, NULL, &count, at);
    if (e != SCH_OK) {
        return e;
    }
    struct sch_record *records = NULL;
    if (count > 0) {
        records = calloc(count, sizeof *records);
        if (records == NULL) {
            return SCH_ERR_NOMEM;
        }
        (void)walk(buf, len, records, &count, at);
    }
    out->network = network;
    out->count = count;
    out->records = records;
    return SCH_OK;
}

/* Reads the whole file at `path` into a new buffer. */
static enum sch_error read_all(const char *path, uint8_t **data, size_t *len)
{
    FILE *f = fopen(path, "rb");
    if (f == NULL) {
        return SCH_ERR_IO;
    }
    size_t cap = 1 << 16;
    size_t n = 0;
    uint8_t *buf = malloc(cap);
    enum sch_error e = buf == NULL ? SCH_ERR_NOMEM : SCH_OK;
    while (e == SCH_OK) {
        if (n == cap) {
            uint8_t *bigger = realloc(buf, cap * 2);
            if (bigger == NULL) {
                e = SCH_ERR_NOMEM;
                break;
            }
            buf = bigger;
            cap *= 2;
        }
        size_t got = fread(buf + n, 1, cap - n, f);
        n += got;
        if (got == 0) {
            if (ferror(f)) {
                e = SCH_ERR_IO;
            }
            break;
        }
    }
    fclose(f);
    if (e != SCH_OK) {
        free(buf);
        return e;
    }
    *data = buf;
    *len = n;
    return SCH_OK;
}

enum sch_error sch_load(const char *path, struct sch_file *out, size_t *at)
{
    uint8_t *data = NULL;
    size_t len = 0;
    memset(out, 0, sizeof *out);
    *at = 0;
    enum sch_error e = read_all(path, &data, &len);
    if (e != SCH_OK) {
        return e;
    }
    e = sch_parse(data, len, out, at);
    if (e != SCH_OK) {
        free(data);
        return e;
    }
    out->data = data;
    return SCH_OK;
}

uint64_t sch_latest_t0(const struct sch_file *f, uint64_t after_ns)
{
    uint64_t latest = UINT64_MAX - after_ns;
    uint64_t planned = 0;
    for (size_t i = 0; i < f->count; i++) {
        planned = f->records[i].planned_ns > planned ? f->records[i].planned_ns : planned;
    }
    return planned > latest ? 0 : latest - planned;
}

int sch_parse_ns(const char *s, uint64_t *ns)
{
    uint64_t v = 0;
    if (*s == '\0') {
        return -1;
    }
    for (; *s != '\0'; s++) {
        if (*s < '0' || *s > '9') {
            return -1;
        }
        uint64_t digit = (uint64_t)(*s - '0');
        if (v > (UINT64_MAX - digit) / 10) {
            return -1;
        }
        v = v * 10 + digit;
    }
    *ns = v;
    return 0;
}

void sch_free(struct sch_file *f)
{
    free(f->records);
    free(f->data);
    memset(f, 0, sizeof *f);
}

/* A short English description of `e`. */
static const char *sch_strerror(enum sch_error e)
{
    switch (e) {
    case SCH_OK:
        return "no error";
    case SCH_ERR_IO:
        return "cannot read the file";
    case SCH_ERR_NOMEM:
        return "out of memory";
    case SCH_ERR_HEADER:
        return "truncated header";
    case SCH_ERR_MAGIC:
        return "wrong magic (not a schedule file)";
    case SCH_ERR_VERSION:
        return "wrong format version (not 1)";
    case SCH_ERR_NETWORK:
        return "unknown network (not 0 or 1)";
    case SCH_ERR_TRUNCATED:
        return "truncated record";
    case SCH_ERR_LENGTH:
        return "record of length 0";
    }
    return "unknown error";
}

void sch_print_error(FILE *to, const char *program, const char *path, enum sch_error e, size_t at)
{
    fprintf(to, "%s: %s: ", program, path);
    if (e == SCH_ERR_TRUNCATED || e == SCH_ERR_LENGTH) {
        fprintf(to, "record %zu: ", at);
    }
    fprintf(to, "%s\n", sch_strerror(e));
}
