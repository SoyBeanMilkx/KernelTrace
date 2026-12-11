#include "writer.h"

#include <errno.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#if defined(__linux__) || defined(__ANDROID__)
#include <sys/syscall.h>
#endif

static void writer_trim_page_cache(struct kt_async_writer *w) {
#if defined(__linux__) || defined(__ANDROID__)
	uint64_t end = w->written_bytes & ~4095ULL;

	if (end <= w->synced_off || end - w->synced_off < KT_WRITER_DROP_WINDOW)
		return;
	if (w->synced_off > w->dropped_off) {
		posix_fadvise(w->fd, (off_t)w->dropped_off,
			(off_t)(w->synced_off - w->dropped_off), POSIX_FADV_DONTNEED);
		w->dropped_off = w->synced_off;
	}
#if defined(SYS_sync_file_range)
	syscall(SYS_sync_file_range, w->fd, (off_t)w->synced_off,
		(off_t)(end - w->synced_off), (unsigned int)KT_SYNC_RANGE_WRITE);
#endif
	w->synced_off = end;
#else
	(void)w;
#endif
}

static int write_all_fd(int fd, const uint8_t *buf, size_t len) {
	size_t off = 0;

	while (off < len) {
		ssize_t n = write(fd, buf + off, len - off);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		if (n == 0)
			return -EIO;
		off += (size_t)n;
	}
	return 0;
}

static int pwrite_all_fd(int fd, const uint8_t *buf, size_t len, off_t pos) {
	size_t off = 0;

	while (off < len) {
		ssize_t n = pwrite(fd, buf + off, len - off, pos + (off_t)off);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		if (n == 0)
			return -EIO;
		off += (size_t)n;
	}
	return 0;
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
			err = write_all_fd(w->fd, buf, len);
			if (err == 0) {
				w->written_bytes += len;
				writer_trim_page_cache(w);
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

int kt_writer_open(struct kt_async_writer *w, const char *path,
	uint32_t chunk_size, uint32_t chunk_count) {
	uint32_t prealloc;

	if (!w || !path || !path[0] || !chunk_size || chunk_count < 2u)
		return -EINVAL;

	memset(w, 0, sizeof(*w));
	w->fd = open(path, O_CREAT | O_TRUNC | O_WRONLY, 0644);
	if (w->fd < 0)
		return -errno;

	w->chunk_size = chunk_size;
	w->chunk_count = chunk_count;
	w->chunks = (struct kt_writer_chunk *)calloc(chunk_count, sizeof(*w->chunks));
	w->free_q = (uint32_t *)malloc(chunk_count * sizeof(uint32_t));
	w->ready_q = (uint32_t *)malloc(chunk_count * sizeof(uint32_t));
	if (!w->chunks || !w->free_q || !w->ready_q) {
		close(w->fd);
		free(w->chunks);
		free(w->free_q);
		free(w->ready_q);
		memset(w, 0, sizeof(*w));
		w->fd = -1;
		return -ENOMEM;
	}

	prealloc = chunk_count < 4u ? chunk_count : 4u;
	for (uint32_t i = 0; i < prealloc; i++) {
		w->chunks[i].buf = (uint8_t *)malloc(chunk_size);
		if (!w->chunks[i].buf) {
			for (uint32_t j = 0; j < i; j++)
				free(w->chunks[j].buf);
			close(w->fd);
			free(w->chunks);
			free(w->free_q);
			free(w->ready_q);
			memset(w, 0, sizeof(*w));
			w->fd = -1;
			return -ENOMEM;
		}
		memset(w->chunks[i].buf, 0, chunk_size);
		w->allocated_chunks++;
	}
	for (uint32_t i = 0; i < chunk_count; i++)
		w->free_q[i] = chunk_count - 1u - i;
	w->free_count = chunk_count;

	pthread_mutex_init(&w->mu, NULL);
	pthread_cond_init(&w->cond_ready, NULL);
	pthread_cond_init(&w->cond_free, NULL);

	if (pthread_create(&w->thread, NULL, writer_thread_fn, w) != 0) {
		int err = -errno;
		pthread_cond_destroy(&w->cond_free);
		pthread_cond_destroy(&w->cond_ready);
		pthread_mutex_destroy(&w->mu);
		for (uint32_t i = 0; i < chunk_count; i++)
			free(w->chunks[i].buf);
		close(w->fd);
		free(w->chunks);
		free(w->free_q);
		free(w->ready_q);
		memset(w, 0, sizeof(*w));
		w->fd = -1;
		return err ? err : -EAGAIN;
	}
	w->thread_started = 1;
	return 0;
}

int kt_writer_write_header(struct kt_async_writer *w,
	const void *hdr, size_t len) {
	int rc;

	if (!w || w->fd < 0 || !hdr || !len)
		return -EINVAL;
	rc = write_all_fd(w->fd, (const uint8_t *)hdr, len);
	if (rc == 0)
		w->written_bytes += (uint64_t)len;
	return rc;
}

uint8_t *kt_writer_acquire(struct kt_async_writer *w, uint32_t *idx_out) {
	uint32_t idx;
	uint8_t *buf;

	if (!w || !idx_out)
		return NULL;

	pthread_mutex_lock(&w->mu);
	while (w->free_count == 0 && w->io_err == 0)
		pthread_cond_wait(&w->cond_free, &w->mu);
	if (w->io_err != 0) {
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

int kt_writer_finish(struct kt_async_writer *w,
	const void *updated_hdr, size_t hdr_len) {
	int err;

	if (!w)
		return -EINVAL;

	if (w->thread_started) {
		pthread_mutex_lock(&w->mu);
		w->closing = 1;
		pthread_cond_broadcast(&w->cond_ready);
		pthread_mutex_unlock(&w->mu);
		pthread_join(w->thread, NULL);
		w->thread_started = 0;
	}

	err = w->io_err;
	if (err == 0 && updated_hdr && hdr_len && w->fd >= 0)
		err = pwrite_all_fd(w->fd, (const uint8_t *)updated_hdr, hdr_len, 0);

	if (w->fd >= 0) {
		close(w->fd);
		w->fd = -1;
	}

	pthread_cond_destroy(&w->cond_free);
	pthread_cond_destroy(&w->cond_ready);
	pthread_mutex_destroy(&w->mu);

	if (w->chunks) {
		for (uint32_t i = 0; i < w->chunk_count; i++)
			free(w->chunks[i].buf);
		free(w->chunks);
		w->chunks = NULL;
	}
	free(w->free_q);
	free(w->ready_q);
	w->free_q = NULL;
	w->ready_q = NULL;
	return err;
}
