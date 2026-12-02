#include "decoder.h"

#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

// Replay the six instructions in loop.S against the recorded pre-instruction state.
static int verify(const uint8_t *data, size_t size, uint64_t iterations) {
	static const uint32_t code[] = {
		0xaa0003e1, 0xaa1f03e0, 0x8b010000, 0xf1000421, 0x54ffffc1, 0xd65f03c0
	};
	struct kt_trace_file_header file;
	if (size < sizeof(file))
		return 1;
	memcpy(&file, data, sizeof(file));
	if (file.magic != KTRACE_FILE_MAGIC || file.version != KTRACE_FILE_VERSION ||
	    file.entry_pc == 0 || file.target_pid <= 0)
		return 1;

	size_t pos = sizeof(file);
	const uint64_t full = (UINT64_C(1) << KTRACE_REG_COUNT) - 1;
	const uint64_t expected_records = 3 * iterations + 3;
	uint64_t regs[KTRACE_REG_COUNT] = {0};
	uint64_t x0 = iterations, x1 = 0, previous_ts = 0;
	int nzcv = -1;
	unsigned op = 0;
	for (uint64_t i = 0; i < expected_records; i++) {
		struct ktrace_record_hdr rec;
		if (size - pos < sizeof(rec))
			goto invalid;
		memcpy(&rec, data + pos, sizeof(rec));
		pos += sizeof(rec);
		if (op >= sizeof(code) / sizeof(code[0]) || rec.pc != file.entry_pc + 4u * op ||
		    rec.insn != code[op] || rec.tid != (uint32_t)file.target_pid ||
		    rec.timestamp < previous_ts || (rec.reg_mask & ~full) ||
		    (rec.flags & ~KTRACE_REC_FULL_REGS) || (i == 0 && !(rec.flags & KTRACE_REC_FULL_REGS)) ||
		    ((i == 0 || (rec.flags & KTRACE_REC_FULL_REGS)) && rec.reg_mask != full))
			goto invalid;
		previous_ts = rec.timestamp;
		size_t bytes = (size_t)__builtin_popcountll(rec.reg_mask) * sizeof(uint64_t);
		if (size - pos < bytes)
			goto invalid;
		for (uint64_t mask = rec.reg_mask; mask; mask &= mask - 1) {
			memcpy(&regs[__builtin_ctzll(mask)], data + pos, sizeof(uint64_t));
			pos += sizeof(uint64_t);
		}
		if (regs[0] != x0 || (i > 0 && regs[1] != x1) ||
		    (nzcv >= 0 && (int)((regs[32] >> 28) & 15) != nzcv))
			goto invalid;
		switch (op) {
		case 0: x1 = x0; break;
		case 1: x0 = 0; break;
		case 2: x0 += x1; break;
		case 3: x1--; nzcv = x1 ? 2 : 6; break;
		}
		op = (op == 4 && x1) ? 2 : op + 1;
		continue;
invalid:
		fprintf(stderr, "Invalid record %" PRIu64 " (expected PC +0x%x)\n", i, 4 * op);
		return 1;
	}
	if (pos != size || op != 6)
		return 1;
	printf("verified_records=%" PRIu64 "\n", expected_records);
	return 0;
}

int main(int argc, char **argv) {
	if (argc != 3) {
		fprintf(stderr, "Usage: %s trace.ktr iterations\n", argv[0]);
		return 2;
	}
	char *end;
	errno = 0;
	uintmax_t iterations = strtoumax(argv[2], &end, 10);
	if (argv[2][0] < '0' || argv[2][0] > '9' || errno || *end ||
	    iterations == 0 || iterations > UINT32_MAX)
		return 2;
	struct stat st;
	int fd = open(argv[1], O_RDONLY);
	if (fd < 0 || fstat(fd, &st) != 0 || st.st_size <= 0)
		return 1;
	size_t size = (size_t)st.st_size;
	const uint8_t *data = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
	close(fd);
	if (data == MAP_FAILED)
		return 1;
	int rc = verify(data, size, iterations);
	munmap((void *)data, size);
	return rc;
}
