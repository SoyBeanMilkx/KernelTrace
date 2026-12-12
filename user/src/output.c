#include "output.h"
#include "io.h"
#include "symbols.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static void discard(struct kt_output *out, int fd) {
	close(fd);
	if (unlink(out->temporary) != 0)
		fprintf(stderr, "cannot remove %s: %s\n", out->temporary, strerror(errno));
	free(out->temporary);
}

int kt_output_open(struct kt_output *out, const char *path,
	const struct kt_trace_file_header *header, uint32_t buf_mb) {
	const char suffix[] = ".partial.XXXXXX";
	size_t size = strlen(path) + sizeof(suffix);
	struct stat st;
	int fd;
	int rc;

	if (!lstat(path, &st)) {
		if (!S_ISREG(st.st_mode))
			return -EINVAL;
	} else if (errno != ENOENT) {
		return -errno;
	}
	out->path = path;
	out->temporary = malloc(size);
	if (!out->temporary)
		return -ENOMEM;
	snprintf(out->temporary, size, "%s%s", path, suffix);
	fd = mkstemp(out->temporary);
	if (fd < 0) {
		rc = -errno;
		free(out->temporary);
		return rc;
	}
	rc = fcntl(fd, F_SETFD, FD_CLOEXEC) < 0 ? -errno : kt_write_all(fd, header, sizeof(*header));
	if (!rc)
		rc = kt_writer_start(&out->writer, fd, KT_CHUNK_BYTES,
			(buf_mb + KT_CHUNK_MB - 1u) / KT_CHUNK_MB);
	if (rc)
		discard(out, fd);
	return rc;
}

void kt_output_abort(struct kt_output *out) {
	kt_writer_finish(&out->writer);
	discard(out, out->writer.fd);
}

int kt_output_finish(struct kt_output *out, struct kt_trace_file_header *header,
	struct kt_trailer_meta *meta, const struct kt_maps_buf *maps, int include_syms,
	uint64_t received, struct kt_trailer_stats *stats) {
	struct kt_async_writer *w = &out->writer;
	char sym_dir[KT_KSYM_MAX_PATH] = {0};
	struct stat st;
	int rc = kt_writer_finish(w);

	meta->written_bytes = w->written_bytes;
	if (fstat(w->fd, &st) < 0) {
		if (!rc)
			rc = -errno;
	} else if (st.st_size < (off_t)sizeof(*header)) {
		rc = -EIO;
	} else {
		meta->written_bytes = (uint64_t)st.st_size - sizeof(*header);
		if (!rc && (w->written_bytes != received || meta->written_bytes != received))
			rc = -EIO;
	}
	if ((meta->cfg_flags & KTRACE_CFG_DEFERRED_MMAP) && header->target_pid > 0) {
		int update = kt_pwrite_all(w->fd, header, sizeof(*header), 0);
		if (update && !rc)
			rc = update;
	}
	if (rc) {
		fprintf(stderr, "writer io error: %d (received=%llu written=%llu)\n", rc,
			(unsigned long long)received, (unsigned long long)meta->written_bytes);
	} else {
		if (include_syms && kt_symbols_default_dir(sym_dir, sizeof(sym_dir)) != 0)
			fprintf(stderr, "warning: symbol directory unavailable\n");
		rc = kt_trailer_append(w->fd, header, meta, maps, sym_dir, include_syms, stats);
		if (rc)
			fprintf(stderr, "trailer append failed: %d\n", rc);
	}
	if (!rc && fsync(w->fd) != 0)
		rc = -errno;
	if (close(w->fd) != 0 && !rc)
		rc = -errno;
	if (!rc && !(meta->result_flags & KT_RESULT_PARTIAL) && rename(out->temporary, out->path) != 0)
		rc = -errno;
	if (rc)
		fprintf(stderr, "output failed: %s\n", strerror(-rc));
	if (rc || (meta->result_flags & KT_RESULT_PARTIAL)) {
		if (meta->written_bytes || received)
			fprintf(stderr, "incomplete output retained: %s\n", out->temporary);
		else if (unlink(out->temporary) != 0)
			fprintf(stderr, "cannot remove %s: %s\n", out->temporary, strerror(errno));
	}
	free(out->temporary);
	return rc;
}
