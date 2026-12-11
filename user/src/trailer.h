#ifndef KTRACE_USER_TRAILER_H
#define KTRACE_USER_TRAILER_H

#include "writer.h"

#include <pthread.h>
#include <stddef.h>
#include <stdint.h>

#define KTRACE_FILE_VERSION_V2 2u
#define KTRACE_TRAILER_MAGIC 0x5452544Bu
#define KTRACE_TRAILER_VERSION 1u
#define KT_MAPS_INIT_CAP (64u * 1024u)
#define KT_MAPS_MAX_BYTES (16u * 1024u * 1024u)

enum kt_tlv_type {
	KT_TLV_META = 1,
	KT_TLV_MAPS = 2,
	KT_TLV_SYMS = 3,
};

struct kt_tlv_hdr {
	uint32_t type;
	uint32_t length;
};

struct kt_trailer_meta {
	uint64_t cntfrq;
	uint64_t total_steps;
	uint64_t dropped_records;
	uint64_t atomic_skips;
	uint64_t ext_skips;
	uint32_t cfg_flags;
	uint32_t reserved;
};

struct kt_trailer_footer {
	uint64_t trailer_offset;
	uint64_t trailer_size;
	uint32_t tlv_count;
	uint32_t flags;
	uint32_t magic;
	uint32_t version;
};

struct kt_maps_buf {
	char *data;
	size_t len;
};

struct kt_maps_async {
	pthread_t thread;
	int32_t pid;
	int started;
	struct kt_maps_buf buf;
};

struct kt_trailer_stats {
	size_t maps_bytes;
	size_t syms_bytes;
	uint32_t sym_libs;
	uint32_t tlv_count;
	uint64_t trailer_size;
};

uint64_t kt_read_cntfrq(void);
int kt_capture_proc_maps(int32_t pid, struct kt_maps_buf *out);
void kt_maps_buf_free(struct kt_maps_buf *buf);
void kt_maps_async_start(struct kt_maps_async *async, int32_t pid);
void kt_maps_async_join(struct kt_maps_async *async, struct kt_maps_buf *out);
int kt_trailer_append(const char *path, struct kt_trace_file_header *fhdr,
	const struct kt_trailer_meta *meta, const struct kt_maps_buf *maps,
	const char *sym_dir, int include_syms, struct kt_trailer_stats *stats_out);

#endif
