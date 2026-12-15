#include "client.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#if defined(__linux__) || defined(__ANDROID__)
#include <sys/syscall.h>
#endif

int kt_resolve_module_maps(int32_t pid, const char *so_name, struct kt_module_maps *out) {
	char path[64];
	char line[1024];
	FILE *fp;

	if (!out || pid <= 0 || !so_name || !so_name[0])
		return -EINVAL;

	memset(out, 0, sizeof(*out));
	snprintf(path, sizeof(path), "/proc/%d/maps", pid);
	fp = fopen(path, "r");
	if (!fp)
		return -errno;

	while (fgets(line, sizeof(line), fp)) {
		unsigned long long start = 0;
		unsigned long long end = 0;
		char perms[8] = {0};
		unsigned long long offset = 0;
		unsigned int dev_maj = 0;
		unsigned int dev_min = 0;
		unsigned long long inode = 0;
		int consumed = 0;
		const char *mapped;

		if (sscanf(line, "%llx-%llx %7s %llx %x:%x %llu %n",
			&start, &end, perms, &offset, &dev_maj, &dev_min,
			&inode, &consumed) < 7)
			continue;

		mapped = line + consumed;
		while (*mapped == ' ' || *mapped == '\t')
			mapped++;
		if (!*mapped || !strstr(mapped, so_name))
			continue;

		if (out->base_addr == 0 || start < out->base_addr)
			out->base_addr = (uint64_t)start;

		if (strchr(perms, 'x') && end > start && out->range_count < KTRACE_MAX_RANGES) {
			out->exec_ranges[out->range_count].start = (uint64_t)start;
			out->exec_ranges[out->range_count].end = (uint64_t)end;
			out->range_count++;
		}
	}

	fclose(fp);
	if (out->range_count == 0)
		return -ENOENT;
	return 0;
}

int kt_resolve_va_vma(int32_t pid, uint64_t va, struct ktrace_va_range *out) {
	char path[64];
	char line[1024];
	FILE *fp;

	if (!out || pid <= 0 || !va)
		return -EINVAL;

	memset(out, 0, sizeof(*out));
	snprintf(path, sizeof(path), "/proc/%d/maps", pid);
	fp = fopen(path, "r");
	if (!fp)
		return -errno;

	while (fgets(line, sizeof(line), fp)) {
		unsigned long long start = 0;
		unsigned long long end = 0;
		char perms[8] = {0};

		if (sscanf(line, "%llx-%llx %7s", &start, &end, perms) < 3)
			continue;
		if (va >= (uint64_t)start && va < (uint64_t)end && strchr(perms, 'x')) {
			out->start = (uint64_t)start;
			out->end = (uint64_t)end;
			fclose(fp);
			return 0;
		}
	}

	fclose(fp);
	return -ENOENT;
}

static int64_t sign_extend(uint64_t val, uint32_t bits) {
	uint64_t shift = 64u - bits;
	return (int64_t)(val << shift) >> shift;
}

int kt_probe_trampoline_target(int32_t pid, uint64_t entry_pc, uint64_t *target_out) {
	char path[64];
	uint32_t insns[8];
	uint64_t lit_regs[32];
	uint32_t lit_valid = 0;

	if (!target_out || pid <= 0 || !entry_pc)
		return -EINVAL;

	*target_out = 0;
	snprintf(path, sizeof(path), "/proc/%d/mem", pid);
	int fd = open(path, O_RDONLY);
	if (fd < 0)
		return -errno;

	ssize_t n = pread(fd, insns, sizeof(insns), (off_t)entry_pc);
	if (n < 16) {
		close(fd);
		return -EIO;
	}

	memset(lit_regs, 0, sizeof(lit_regs));
	uint32_t count = (uint32_t)(n / 4);
	for (uint32_t i = 0; i < count; i++) {
		uint32_t insn = insns[i];
		uint64_t pc = entry_pc + (uint64_t)i * 4u;

		if ((insn & 0xFC000000u) == 0x14000000u) {
			int64_t off = sign_extend(insn & 0x3ffffffu, 26u) << 2;
			*target_out = (uint64_t)((int64_t)pc + off);
			close(fd);
			return 0;
		}

		if ((insn & 0xFF000000u) == 0x58000000u) {
			uint32_t rt = insn & 0x1fu;
			int64_t off = sign_extend((insn >> 5) & 0x7ffffu, 19u) << 2;
			uint64_t lit_addr = (uint64_t)((int64_t)pc + off);
			uint64_t val = 0;
			if (pread(fd, &val, sizeof(val), (off_t)lit_addr) == (ssize_t)sizeof(val)) {
				lit_regs[rt] = val;
				lit_valid |= (1u << rt);
			}
			continue;
		}

		if ((insn & 0xFFFFFC1Fu) == 0xD61F0000u) {
			uint32_t rn = (insn >> 5) & 0x1fu;
			if ((lit_valid & (1u << rn)) && lit_regs[rn]) {
				*target_out = lit_regs[rn];
				close(fd);
				return 0;
			}
			break;
		}
	}

	close(fd);
	return -ENOENT;
}

static void fill_req_hdr(struct ktrace_req_hdr *hdr, uint16_t op, uint32_t size) {
	hdr->magic = KTRACE_MAGIC;
	hdr->abi_major = KTRACE_ABI_MAJOR;
	hdr->abi_minor = ktrace_record_op(op) ? KTRACE_ABI_MINOR : KTRACE_ABI_REQUEST_MINOR;
	hdr->op = op;
	hdr->flags = 0;
	hdr->struct_size = size;
}

static int call_rpc(const void *req, uint32_t req_size, void *rsp, uint32_t rsp_size) {
#if defined(__linux__) || defined(__ANDROID__)
	long res;

	do {
		res = syscall(SYS_prctl,
			(unsigned long)KTRACE_PRCTL_RPC,
			(unsigned long)req,
			(unsigned long)req_size,
			(unsigned long)rsp,
			(unsigned long)rsp_size);
	} while (res < 0 && errno == EINTR);

	if (res < 0)
		return -errno;
	if (res != 0)
		return -EPROTO;

	const struct ktrace_rsp_hdr *hdr = (const struct ktrace_rsp_hdr *)rsp;
	const struct ktrace_req_hdr *request = req;
	if (hdr->magic != KTRACE_MAGIC || hdr->abi_major != KTRACE_ABI_MAJOR ||
	    hdr->struct_size < sizeof(*hdr) || hdr->struct_size > rsp_size)
		return -EPROTO;
	if ((request->op == KTRACE_OP_PING || ktrace_record_op(request->op)) &&
	    hdr->abi_minor != KTRACE_ABI_MINOR) {
		fprintf(stderr, "incompatible record ABI: kernel %u.%u, CLI %u.%u\n",
			hdr->abi_major, hdr->abi_minor, KTRACE_ABI_MAJOR, KTRACE_ABI_MINOR);
		return -EPROTO;
	}
	return hdr->status;
#else
	(void)req;
	(void)req_size;
	(void)rsp;
	(void)rsp_size;
	return -ENOSYS;
#endif
}

int kt_client_ping(void) {
	struct ktrace_req_hdr req;
	struct ktrace_rsp_hdr rsp;

	memset(&req, 0, sizeof(req));
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req, KTRACE_OP_PING, sizeof(req));
	return call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
}

int kt_client_configure(const struct ktrace_config_req *cfg) {
	struct ktrace_config_req req;
	struct ktrace_rsp_hdr rsp;

	if (!cfg)
		return -EINVAL;
	req = *cfg;
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req.hdr, KTRACE_OP_CONFIGURE, sizeof(req));
	return call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
}

int kt_client_start(void) {
	struct ktrace_req_hdr req;
	struct ktrace_rsp_hdr rsp;

	memset(&req, 0, sizeof(req));
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req, KTRACE_OP_START, sizeof(req));
	return call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
}

int kt_client_stop(void) {
	struct ktrace_req_hdr req;
	struct ktrace_rsp_hdr rsp;

	memset(&req, 0, sizeof(req));
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req, KTRACE_OP_STOP, sizeof(req));
	return call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
}

int kt_client_drain_stop(void) {
	struct ktrace_req_hdr req;
	struct ktrace_rsp_hdr rsp;

	memset(&req, 0, sizeof(req));
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req, KTRACE_OP_DRAIN_STOP, sizeof(req));
	return call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
}

int kt_client_prepare_unload(void) {
	struct ktrace_req_hdr req;
	struct ktrace_rsp_hdr rsp;

	memset(&req, 0, sizeof(req));
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req, KTRACE_OP_PREPARE_UNLOAD, sizeof(req));
	return call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
}

int kt_client_status(struct ktrace_status_rsp *out) {
	struct ktrace_req_hdr req;

	if (!out)
		return -EINVAL;
	memset(&req, 0, sizeof(req));
	memset(out, 0, sizeof(*out));
	fill_req_hdr(&req, KTRACE_OP_STATUS, sizeof(req));
	int rc = call_rpc(&req, sizeof(req), out, sizeof(*out));
	if (!rc && out->hdr.struct_size < KTRACE_STATUS_BASE_SIZE)
		return -EPROTO;
	return rc;
}

int kt_client_drain(uint8_t *buf, uint32_t buf_size,
	uint32_t *bytes_written, uint32_t *dropped) {
	struct ktrace_drain_req req;
	struct ktrace_drain_rsp rsp;

	if (!buf || !buf_size)
		return -EINVAL;
	memset(&req, 0, sizeof(req));
	memset(&rsp, 0, sizeof(rsp));
	fill_req_hdr(&req.hdr, KTRACE_OP_DRAIN, sizeof(req));
	req.user_buf = (uint64_t)(uintptr_t)buf;
	req.user_buf_size = buf_size;

	int rc = call_rpc(&req, sizeof(req), &rsp, sizeof(rsp));
	if (rsp.hdr.struct_size != sizeof(rsp) || rsp.hdr.status != rc ||
	    rsp.hdr.magic != KTRACE_MAGIC || rsp.hdr.abi_major != KTRACE_ABI_MAJOR)
		return rc ? rc : -EPROTO;
	if (bytes_written)
		*bytes_written = rsp.bytes_written;
	if (dropped)
		*dropped = rsp.records_dropped;
	return rc;
}
