#include "client.h"
#include "resolve.h"
#include "session.h"
#include "symbols.h"

#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int stopped;
static unsigned int batches;
static const char maps_text[] = "00001000-00002000 r-xp 00000000 00:00 0 /sample.so\n";
static const uint64_t snap_value = 0x1020304050607080ULL;
static const uint32_t batch_rows = 32768;
static const uint32_t batch_count = 6;

static int scenario(const char *name) {
	return !strcmp(getenv("SCENARIO"), name);
}

ssize_t test_write(int fd, const void *buf, size_t len) {
	if (scenario("mid-write")) {
		if (len == sizeof(struct ktrace_record_hdr))
			len = 13;
		else if (len == sizeof(struct ktrace_record_hdr) - 13) {
			errno = ENOSPC;
			return -1;
		}
	}
	if (scenario("disk") && len == sizeof(struct ktrace_record_hdr)) {
		errno = ENOSPC;
		return -1;
	}
	if (scenario("footer") && len == sizeof(struct kt_trailer_footer))
		return 0;
	if (scenario("short") && len > 7)
		len = 7;
	return write(fd, buf, len);
}

ssize_t test_pwrite(int fd, const void *buf, size_t len, off_t pos) {
	if (scenario("mid-version")) {
		if (len == sizeof(uint32_t) && *(const uint8_t *)buf == KTRACE_FILE_VERSION_V2)
			len = 1;
		else if (len == sizeof(uint32_t) - 1) {
			errno = EIO;
			return -1;
		}
	}
	if (scenario("version") && len == sizeof(uint32_t) &&
	    !memcmp(buf, &(uint32_t){KTRACE_FILE_VERSION_V2}, len)) {
		errno = EIO;
		return -1;
	}
	return pwrite(fd, buf, len, pos);
}

int test_sync(int fd) {
	if (!scenario("sync"))
		return fsync(fd);
	errno = EIO;
	return -1;
}

int test_close(int fd) {
	int rc = close(fd);

	if (!scenario("close"))
		return rc;
	errno = EIO;
	return -1;
}

int test_rename(const char *src, const char *dst) {
	if (!scenario("rename"))
		return rename(src, dst);
	errno = EACCES;
	return -1;
}

int kt_client_configure(const struct ktrace_config_req *cfg) {
	(void)cfg;
	return scenario("busy") ? -EBUSY : 0;
}

int kt_client_start(void) {
	return scenario("start") ? -EIO : 0;
}

int kt_client_stop(void) {
	stopped = 1;
	return scenario("stop") ? -EIO : 0;
}

int kt_client_status(struct ktrace_status_rsp *out) {
	memset(out, 0, sizeof(*out));
	if (stopped && scenario("status"))
		return -EIO;
	out->hdr.struct_size = scenario("legacy") ? KTRACE_STATUS_BASE_SIZE : sizeof(*out);
	out->total_steps = scenario("backlog") ? 67 : 1;
	out->produced_bytes = out->total_steps * sizeof(struct ktrace_record_hdr);
	out->stop_reason = KTRACE_STOP_RETURN;
	if (scenario("chunks")) {
		out->total_steps = batch_rows * batch_count;
		out->produced_bytes = out->total_steps * (sizeof(struct ktrace_record_hdr) + sizeof(uint64_t));
	}
	if (scenario("metadata"))
		out->produced_bytes += sizeof(struct ktrace_record_hdr) + sizeof(snap_value);
	if (scenario("loop")) {
		out->stop_reason = KTRACE_STOP_LOOP;
		out->loop_breaks = 1;
	}
	if (scenario("mismatch"))
		out->produced_bytes++;
	if (scenario("drops")) {
		out->dropped_snap = 2;
		out->dropped_records = 3;
	}
	if (scenario("slots"))
		out->slot_failures = 1;
	if (scenario("error"))
		out->record_errors = 1;
	return 0;
}

int kt_client_drain(uint8_t *buf, uint32_t size, uint32_t *n, uint32_t *drops) {
	struct ktrace_record_hdr record = {
		.pc = 4096,
		.insn = 0xd503201f,
		.tid = 7,
		.invocation_id = 1,
	};

	*n = *drops = 0;
	if (size < sizeof(record))
		return -EINVAL;
	if (scenario("empty"))
		return 0;
	if (scenario("chunks")) {
		uint64_t value;

		if (batches == batch_count)
			return 0;
		if (size < batch_rows * (sizeof(record) + sizeof(value)))
			return -EINVAL;
		record.timestamp = ++batches;
		record.reg_mask = 1;
		value = snap_value + batches;
		for (uint32_t i = 0; i < batch_rows; i++) {
			memcpy(buf + *n, &record, sizeof(record));
			*n += sizeof(record);
			memcpy(buf + *n, &value, sizeof(value));
			*n += sizeof(value);
		}
		return 0;
	}
	if (scenario("backlog") && !stopped) {
		raise(SIGINT);
		return 0;
	}
	if (batches >= (scenario("backlog") ? 67u : 1u))
		return 0;
	record.timestamp = ++batches;
	memcpy(buf, &record, sizeof(record));
	*n = sizeof(record);
	if (scenario("metadata")) {
		if (size - *n < sizeof(record) + sizeof(snap_value))
			return -EINVAL;
		record.pc = 0x3450;
		record.flags = KTRACE_REC_MEM_SNAP;
		record.reg_mask = 1;
		record.insn = sizeof(snap_value);
		memcpy(buf + *n, &record, sizeof(record));
		*n += sizeof(record);
		memcpy(buf + *n, &snap_value, sizeof(snap_value));
		*n += sizeof(snap_value);
	}
	return scenario("partial") ? -EFAULT : 0;
}

int kt_prepare(struct kt_session *s, const struct kt_options *o) {
	s->cfg.cfg_flags = o->flags;
	s->header.magic = KTRACE_FILE_MAGIC;
	s->header.version = KTRACE_FILE_VERSION;
	if (scenario("metadata") || scenario("sym-error")) {
		s->maps.data = strdup(maps_text);
		s->maps.len = strlen(maps_text);
	}
	return 0;
}

void kt_attached(struct kt_session *s, const struct ktrace_status_rsp *st, int final) {
	(void)s;
	(void)st;
	(void)final;
	abort();
}

int kt_detect_cpu_topo(struct kt_cpu_topo *topo) {
	(void)topo;
	return -ENOSYS;
}

int kt_affinity_apply(struct kt_affinity *saved, int32_t pid, uint64_t mask) {
	(void)saved;
	(void)pid;
	(void)mask;
	abort();
}

int kt_affinity_restore(struct kt_affinity *saved) {
	(void)saved;
	return 0;
}

int kt_valid_pkg_name(const char *pkg) {
	(void)pkg;
	return 0;
}

int kt_force_stop_pkg(const char *pkg) {
	(void)pkg;
	abort();
}

int kt_launch_pkg(const char *pkg) {
	(void)pkg;
	abort();
}

int kt_symbols_default_dir(char *dir, size_t size) {
	if ((!scenario("metadata") && !scenario("sym-error")) || size < 2)
		return -ENOENT;
	strcpy(dir, ".");
	return 0;
}

uint32_t kt_symbols_find_in_maps(const char *maps, struct kt_sym_target *targets, uint32_t max) {
	if (!max || strcmp(maps, maps_text))
		abort();
	targets[0] = (struct kt_sym_target){.so_name = "sample.so", .path = "/sample.so"};
	return 1;
}

int kt_symbols_ensure(const char *dir, const char *path, const char *name, uint8_t **buf, size_t *size) {
	const char symbol[] = "demo";
	struct kt_ksym_header header = {
		.magic = KT_KSYM_MAGIC,
		.version = KT_KSYM_VERSION,
		.sym_count = 1,
		.strtab_size = sizeof(symbol),
		.so_name = "sample.so",
	};
	struct kt_ksym_entry entry = {.size = 4};

	if (strcmp(dir, ".") || strcmp(path, "/sample.so") || strcmp(name, header.so_name))
		abort();
	if (scenario("sym-error"))
		return -EIO;
	*size = sizeof(header) + sizeof(entry) + sizeof(symbol);
	*buf = malloc(*size);
	if (!*buf)
		return -ENOMEM;
	memcpy(*buf, &header, sizeof(header));
	memcpy(*buf + sizeof(header), &entry, sizeof(entry));
	memcpy(*buf + sizeof(header) + sizeof(entry), symbol, sizeof(symbol));
	return 0;
}

int main(int argc, char **argv) {
	struct kt_options opts;

	if (kt_parse_options(argc, argv, &opts))
		return 2;
	return kt_run(&opts);
}
