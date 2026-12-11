#include "trailer.h"
#include "symbols.h"

#include <errno.h>
#include <fcntl.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

static int write_all_fd(int fd, const void *buf, size_t len) {
	const uint8_t *p = (const uint8_t *)buf;
	size_t done = 0;

	while (done < len) {
		ssize_t n = write(fd, p + done, len - done);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		done += (size_t)n;
	}
	return 0;
}

static int pwrite_all_fd(int fd, const void *buf, size_t len, off_t off) {
	const uint8_t *p = (const uint8_t *)buf;
	size_t done = 0;

	while (done < len) {
		ssize_t n = pwrite(fd, p + done, len - done, off + (off_t)done);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		done += (size_t)n;
	}
	return 0;
}

static int write_tlv(int fd, uint32_t type, const void *payload, size_t len,
	uint64_t *bytes_written, uint32_t *tlv_count) {
	struct kt_tlv_hdr hdr;
	int rc;

	if (len > UINT32_MAX)
		return -EFBIG;
	hdr.type = type;
	hdr.length = (uint32_t)len;
	rc = write_all_fd(fd, &hdr, sizeof(hdr));
	if (rc != 0)
		return rc;
	if (len > 0) {
		rc = write_all_fd(fd, payload, len);
		if (rc != 0)
			return rc;
	}
	*bytes_written += sizeof(hdr) + (uint64_t)len;
	(*tlv_count)++;
	return 0;
}

uint64_t kt_read_cntfrq(void) {
#if defined(__aarch64__)
	uint64_t val = 0;
	__asm__ __volatile__("mrs %0, cntfrq_el0" : "=r"(val));
	return val;
#else
	return 0;
#endif
}

int kt_capture_proc_maps(int32_t pid, struct kt_maps_buf *out) {
	char path[64];
	int fd;
	size_t cap = KT_MAPS_INIT_CAP;
	size_t len = 0;
	char *buf;

	if (pid <= 0 || !out)
		return -EINVAL;
	snprintf(path, sizeof(path), "/proc/%d/maps", pid);
	fd = open(path, O_RDONLY);
	if (fd < 0)
		return -errno;

	buf = (char *)malloc(cap);
	if (!buf) {
		close(fd);
		return -ENOMEM;
	}

	for (;;) {
		if (len + 4096u >= cap) {
			size_t next_cap = cap * 2u;
			if (next_cap > KT_MAPS_MAX_BYTES)
				next_cap = KT_MAPS_MAX_BYTES;
			if (len + 1u >= next_cap)
				break;
			char *next = (char *)realloc(buf, next_cap);
			if (!next) {
				free(buf);
				close(fd);
				return -ENOMEM;
			}
			buf = next;
			cap = next_cap;
		}
		ssize_t n = read(fd, buf + len, cap - len - 1u);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			int err = -errno;
			free(buf);
			close(fd);
			return err;
		}
		if (n == 0)
			break;
		len += (size_t)n;
	}
	close(fd);

	if (len == 0) {
		free(buf);
		return -ENOENT;
	}
	buf[len] = '\0';
	free(out->data);
	out->data = buf;
	out->len = len;
	return 0;
}

void kt_maps_buf_free(struct kt_maps_buf *buf) {
	if (!buf)
		return;
	free(buf->data);
	buf->data = NULL;
	buf->len = 0;
}

static void *maps_async_worker(void *arg) {
	struct kt_maps_async *async = (struct kt_maps_async *)arg;
	struct sched_param sp;

	memset(&sp, 0, sizeof(sp));
	sched_setscheduler(0, SCHED_OTHER, &sp);
	setpriority(PRIO_PROCESS, 0, 5);
	usleep(150000);
	kt_capture_proc_maps(async->pid, &async->buf);
	return NULL;
}

void kt_maps_async_start(struct kt_maps_async *async, int32_t pid) {
	if (!async || pid <= 0 || async->started)
		return;
	memset(async, 0, sizeof(*async));
	async->pid = pid;
	if (pthread_create(&async->thread, NULL, maps_async_worker, async) == 0)
		async->started = 1;
}

void kt_maps_async_join(struct kt_maps_async *async, struct kt_maps_buf *out) {
	if (!async || !async->started)
		return;
	pthread_join(async->thread, NULL);
	async->started = 0;
	if (out && !out->data && async->buf.data) {
		out->data = async->buf.data;
		out->len = async->buf.len;
		async->buf.data = NULL;
		async->buf.len = 0;
	}
	kt_maps_buf_free(&async->buf);
}

int kt_trailer_append(const char *path, struct kt_trace_file_header *fhdr,
	const struct kt_trailer_meta *meta, const struct kt_maps_buf *maps,
	const char *sym_dir, int include_syms, struct kt_trailer_stats *stats_out) {
	struct kt_trailer_stats stats;
	struct kt_trailer_footer footer;
	uint64_t trailer_offset;
	uint64_t trailer_bytes = 0;
	uint32_t tlv_count = 0;
	off_t end_off;
	int fd;
	int rc;

	if (!path || !fhdr)
		return -EINVAL;
	memset(&stats, 0, sizeof(stats));

	fd = open(path, O_RDWR);
	if (fd < 0)
		return -errno;

	end_off = lseek(fd, 0, SEEK_END);
	if (end_off < (off_t)sizeof(*fhdr)) {
		rc = end_off < 0 ? -errno : -EINVAL;
		close(fd);
		return rc;
	}
	trailer_offset = (uint64_t)end_off;

	if (meta) {
		rc = write_tlv(fd, KT_TLV_META, meta, sizeof(*meta),
			&trailer_bytes, &tlv_count);
		if (rc != 0)
			goto fail;
	}

	if (maps && maps->data && maps->len > 0) {
		rc = write_tlv(fd, KT_TLV_MAPS, maps->data, maps->len,
			&trailer_bytes, &tlv_count);
		if (rc != 0)
			goto fail;
		stats.maps_bytes = maps->len;
	}

	if (include_syms && maps && maps->data && maps->len > 0 &&
	    sym_dir && sym_dir[0]) {
		struct kt_sym_target targets[KT_KSYM_MAX_LIBS];
		uint32_t target_count = kt_symbols_find_in_maps(
			maps->data, targets, KT_KSYM_MAX_LIBS);

		for (uint32_t i = 0; i < target_count; i++) {
			uint8_t *blob = NULL;
			size_t blob_len = 0;
			if (kt_symbols_ensure(sym_dir, targets[i].path,
			    targets[i].so_name, &blob, &blob_len) != 0)
				continue;
			if (blob && blob_len > 0) {
				rc = write_tlv(fd, KT_TLV_SYMS, blob, blob_len,
					&trailer_bytes, &tlv_count);
				free(blob);
				if (rc != 0)
					goto fail;
				stats.sym_libs++;
				stats.syms_bytes += blob_len;
			} else {
				free(blob);
			}
		}
	}

	memset(&footer, 0, sizeof(footer));
	footer.trailer_offset = trailer_offset;
	footer.trailer_size = trailer_bytes + (uint64_t)sizeof(footer);
	footer.tlv_count = tlv_count;
	footer.flags = 0;
	footer.magic = KTRACE_TRAILER_MAGIC;
	footer.version = KTRACE_TRAILER_VERSION;

	rc = write_all_fd(fd, &footer, sizeof(footer));
	if (rc != 0)
		goto fail;

	fhdr->version = KTRACE_FILE_VERSION_V2;
	rc = pwrite_all_fd(fd, fhdr, sizeof(*fhdr), 0);
	if (rc != 0)
		goto fail;

	close(fd);
	stats.tlv_count = tlv_count;
	stats.trailer_size = footer.trailer_size;
	if (stats_out)
		*stats_out = stats;
	return 0;

fail:
	if (ftruncate(fd, (off_t)trailer_offset) != 0)
		(void)0;
	close(fd);
	return rc;
}
