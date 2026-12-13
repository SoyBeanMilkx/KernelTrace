#include "writer.h"
#include "io.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#if defined(__linux__) || defined(__ANDROID__)
#include <sys/syscall.h>
#endif

static void writer_start_writeback(struct kt_async_writer *w) {
#if defined(SYS_sync_file_range)
	uint64_t end = (sizeof(struct kt_trace_file_header) + w->written_bytes) & ~4095ULL;

	if (end <= w->synced_off || end - w->synced_off < KT_WRITER_WRITEBACK_WINDOW)
		return;
	if (syscall(SYS_sync_file_range, w->fd, (off_t)w->synced_off,
		(off_t)(end - w->synced_off), (unsigned int)KT_SYNC_RANGE_WRITE) == 0)
		w->synced_off = end;
#else
	(void)w;
#endif
}

static void *writer_thread_fn(void *arg) {
	struct kt_async_writer *w = (struct kt_async_writer *)arg;

	for (;;) {
		uint32_t idx;
		uint8_t *buf;
		uint32_t len;
		int err = 0;

		pthread_mutex_lock(&w->mu);
		while (w->ready_count == 0 && !w->closing)
			pthread_cond_wait(&w->cond_ready, &w->mu);
		if (w->ready_count == 0 && w->closing) {
			pthread_mutex_unlock(&w->mu);
			break;
		}
		idx = w->ready_q[w->ready_head];
		w->ready_head = (w->ready_head + 1u) % w->chunk_count;
		w->ready_count--;
		buf = w->chunks[idx].buf;
		len = w->chunks[idx].len;
		err = w->io_err;
		pthread_mutex_unlock(&w->mu);

		if (err == 0 && len > 0) {
			err = kt_write_all(w->fd, buf, len);
			if (err == 0) {
				w->written_bytes += len;
				writer_start_writeback(w);
			}
		}

		pthread_mutex_lock(&w->mu);
		if (err != 0 && w->io_err == 0)
			w->io_err = err;
		w->chunks[idx].len = 0;
		w->free_q[w->free_count++] = idx;
		pthread_cond_signal(&w->cond_free);
		pthread_mutex_unlock(&w->mu);
	}
	return NULL;
}

static void free_chunks(struct kt_async_writer *w) {
	if (w->chunks) {
		for (uint32_t i = 0; i < w->chunk_count; i++)
			free(w->chunks[i].buf);
	}
	free(w->chunks);
	free(w->free_q);
	free(w->ready_q);
}

int kt_writer_start(struct kt_async_writer *w, int fd, uint32_t chunk_size, uint32_t chunk_count) {
	int err = ENOMEM;

	if (fd < 0 || !chunk_size || !chunk_count)
		return -EINVAL;
	memset(w, 0, sizeof(*w));
	w->fd = fd;
	w->chunk_size = chunk_size;
	w->chunk_count = chunk_count;
	w->chunks = calloc(chunk_count, sizeof(*w->chunks));
	w->free_q = malloc(chunk_count * sizeof(*w->free_q));
	w->ready_q = malloc(chunk_count * sizeof(*w->ready_q));
	if (!w->chunks || !w->free_q || !w->ready_q)
		goto fail;
	for (uint32_t i = 0; i < chunk_count; i++) {
		w->free_q[i] = chunk_count - 1u - i;
		if (i < KT_WRITER_PREFAULT_CHUNKS) {
			w->chunks[i].buf = malloc(chunk_size);
			if (!w->chunks[i].buf)
				goto fail;
			memset(w->chunks[i].buf, 0, chunk_size);
			w->allocated_chunks++;
		}
	}
	w->free_count = chunk_count;
	err = pthread_mutex_init(&w->mu, NULL);
	if (err)
		goto fail;
	err = pthread_cond_init(&w->cond_ready, NULL);
	if (err)
		goto destroy_mutex;
	err = pthread_cond_init(&w->cond_free, NULL);
	if (err)
		goto destroy_ready;
	err = pthread_create(&w->thread, NULL, writer_thread_fn, w);
	if (!err)
		return 0;
	pthread_cond_destroy(&w->cond_free);
destroy_ready:
	pthread_cond_destroy(&w->cond_ready);
destroy_mutex:
	pthread_mutex_destroy(&w->mu);
fail:
	free_chunks(w);
	return -err;
}

uint8_t *kt_writer_acquire(struct kt_async_writer *w, uint32_t *idx_out) {
	uint32_t idx;
	uint8_t *buf;

	pthread_mutex_lock(&w->mu);
	while (w->free_count == 0 && w->io_err == 0)
		pthread_cond_wait(&w->cond_free, &w->mu);
	if (w->io_err != 0) {
		errno = -w->io_err;
		pthread_mutex_unlock(&w->mu);
		return NULL;
	}
	idx = w->free_q[--w->free_count];
	buf = w->chunks[idx].buf;
	pthread_mutex_unlock(&w->mu);

	if (!buf) {
		buf = (uint8_t *)malloc(w->chunk_size);
		if (!buf) {
			kt_writer_recycle(w, idx);
			errno = ENOMEM;
			return NULL;
		}
		pthread_mutex_lock(&w->mu);
		w->chunks[idx].buf = buf;
		w->allocated_chunks++;
		pthread_mutex_unlock(&w->mu);
	}

	*idx_out = idx;
	return buf;
}

void kt_writer_commit(struct kt_async_writer *w, uint32_t idx, uint32_t len) {
	pthread_mutex_lock(&w->mu);
	w->chunks[idx].len = len;
	w->ready_q[w->ready_tail] = idx;
	w->ready_tail = (w->ready_tail + 1u) % w->chunk_count;
	w->ready_count++;
	if (w->ready_count > w->peak_queued)
		w->peak_queued = w->ready_count;
	pthread_cond_signal(&w->cond_ready);
	pthread_mutex_unlock(&w->mu);
}

void kt_writer_recycle(struct kt_async_writer *w, uint32_t idx) {
	pthread_mutex_lock(&w->mu);
	w->chunks[idx].len = 0;
	w->free_q[w->free_count++] = idx;
	pthread_cond_signal(&w->cond_free);
	pthread_mutex_unlock(&w->mu);
}

int kt_writer_finish(struct kt_async_writer *w) {
	pthread_mutex_lock(&w->mu);
	w->closing = 1;
	pthread_cond_signal(&w->cond_ready);
	pthread_mutex_unlock(&w->mu);
	pthread_join(w->thread, NULL);
	pthread_cond_destroy(&w->cond_free);
	pthread_cond_destroy(&w->cond_ready);
	pthread_mutex_destroy(&w->mu);
	free_chunks(w);
	return w->io_err;
}
