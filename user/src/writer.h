#ifndef KTRACE_USER_WRITER_H
#define KTRACE_USER_WRITER_H

#include <abi.h>
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>

#define KTRACE_FILE_MAGIC 0x4652544Bu
#define KTRACE_FILE_VERSION 1u
#define KT_WRITER_DROP_WINDOW (32u * 1024u * 1024u)
#define KT_SYNC_RANGE_WRITE 2u

struct kt_trace_file_header {
	uint32_t magic;
	uint32_t version;
	int32_t target_pid;
	uint32_t range_count;
	uint64_t module_base;
	uint64_t entry_pc;
	char module_name[128];
	struct ktrace_va_range ranges[KTRACE_MAX_RANGES];
};

struct kt_writer_chunk {
	uint8_t *buf;
	uint32_t len;
};

struct kt_async_writer {
	int fd;
	uint32_t chunk_size;
	uint32_t chunk_count;
	struct kt_writer_chunk *chunks;
	uint32_t *free_q;
	uint32_t free_count;
	uint32_t *ready_q;
	uint32_t ready_head;
	uint32_t ready_tail;
	uint32_t ready_count;
	uint32_t peak_queued;
	uint32_t allocated_chunks;
	uint64_t written_bytes;
	uint64_t synced_off;
	uint64_t dropped_off;
	int closing;
	int io_err;
	int thread_started;
	pthread_t thread;
	pthread_mutex_t mu;
	pthread_cond_t cond_ready;
	pthread_cond_t cond_free;
};

int kt_writer_open(struct kt_async_writer *w, const char *path,
	uint32_t chunk_size, uint32_t chunk_count);
int kt_writer_write_header(struct kt_async_writer *w,
	const void *hdr, size_t len);
uint8_t *kt_writer_acquire(struct kt_async_writer *w, uint32_t *idx_out);
void kt_writer_commit(struct kt_async_writer *w, uint32_t idx, uint32_t len);
void kt_writer_recycle(struct kt_async_writer *w, uint32_t idx);
int kt_writer_finish(struct kt_async_writer *w,
	const void *updated_hdr, size_t hdr_len);

#endif
