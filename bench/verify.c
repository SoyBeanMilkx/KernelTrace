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

static const uint32_t sum_code[] = {
	0xaa0003e1, 0xaa1f03e0, 0x8b010000, 0xf1000421, 0x54ffffc1, 0xd65f03c0
};
static const uint32_t ldp_code[] = {
	0x10000141, 0xaa1f03e2, 0xaa1f03e3, 0xa8c10c22, 0xa8ff0c22,
	0xf1000400, 0x54ffffa1, 0x8b030040, 0xd65f03c0
};

static void subtract_one(uint64_t *value, uint64_t *pstate) {
	(*value)--;
	uint64_t nzcv = *value ? 2 : 6;  // The benchmark counter is a positive uint32_t.
	*pstate = (*pstate & ~(UINT64_C(15) << 28)) | (nzcv << 28);
}

static unsigned replay_sum(unsigned op, uint64_t regs[]) {
	switch (op) {
	case 0: regs[1] = regs[0]; break;
	case 1: regs[0] = 0; break;
	case 2: regs[0] += regs[1]; break;
	case 3: subtract_one(&regs[1], &regs[32]); break;
	case 4: if (regs[1]) return 2; break;
	}
	return op + 1;
}

static unsigned replay_ldp(unsigned op, uint64_t regs[], uint64_t entry) {
	switch (op) {
	case 0: regs[1] = entry + 40; break;
	case 1: regs[2] = 0; break;
	case 2: regs[3] = 0; break;
	case 3: regs[2] = 11; regs[3] = 22; regs[1] += 16; break;
	case 4: regs[2] = 33; regs[3] = 44; regs[1] -= 16; break;
	case 5: subtract_one(&regs[0], &regs[32]); break;
	case 6: if (regs[0]) return 3; break;
	case 7: regs[0] = regs[2] + regs[3]; break;
	}
	return op + 1;
}

static int verify(const uint8_t *data, size_t size, uint64_t iterations, int ldp) {
	const uint32_t *code = ldp ? ldp_code : sum_code;
	const unsigned code_len = (ldp ? sizeof(ldp_code) : sizeof(sum_code)) / sizeof(uint32_t);
	struct kt_trace_file_header file;
	if (size < sizeof(file))
		return 1;
	memcpy(&file, data, sizeof(file));
	if (file.magic != KTRACE_FILE_MAGIC || file.version != KTRACE_FILE_VERSION ||
	    file.entry_pc == 0 || file.target_pid <= 0)
		return 1;

	size_t pos = sizeof(file);
	const uint64_t full_mask = (UINT64_C(1) << KTRACE_REG_COUNT) - 1;
	const uint64_t expected_records = ldp ? 4 * iterations + 5 : 3 * iterations + 3;
	uint64_t regs[KTRACE_REG_COUNT] = {0}, expected[KTRACE_REG_COUNT];
	uint64_t histogram[KTRACE_REG_COUNT + 1] = {0};
	uint64_t previous_ts = 0, full_frames = 0;
	uint16_t first_cpu = 0, previous_cpu = 0;
	uint64_t cpu_changes = 0;
	unsigned op = 0;
	for (uint64_t i = 0; i < expected_records; i++) {
		struct ktrace_record_hdr rec;
		if (size - pos < sizeof(rec))
			goto invalid;
		memcpy(&rec, data + pos, sizeof(rec));
		pos += sizeof(rec);
		int full = (i % 256 == 0 || rec.cpu != previous_cpu);
		if (op >= code_len || rec.pc != file.entry_pc + 4u * op ||
		    rec.insn != code[op] || rec.tid != (uint32_t)file.target_pid ||
		    rec.timestamp < previous_ts || (rec.reg_mask & ~full_mask) ||
		    rec.flags != (full ? KTRACE_REC_FULL_REGS : 0) ||
		    (full && rec.reg_mask != full_mask))
			goto invalid;
		if (i == 0)
			first_cpu = rec.cpu;
		else if (rec.cpu != previous_cpu)
			cpu_changes++;
		previous_cpu = rec.cpu;
		previous_ts = rec.timestamp;
		unsigned count = (unsigned)__builtin_popcountll(rec.reg_mask);
		if (size - pos < count * sizeof(uint64_t))
			goto invalid;
		for (uint64_t mask = rec.reg_mask; mask; mask &= mask - 1) {
			unsigned reg = (unsigned)__builtin_ctzll(mask);
			uint64_t value;
			memcpy(&value, data + pos, sizeof(value));
			if (!full && regs[reg] == value)
				goto invalid;
			regs[reg] = value;
			pos += sizeof(value);
		}
		if (i == 0) {
			memcpy(expected, regs, sizeof(expected));
			expected[0] = iterations;
		}
		// The loop determines NZCV. Exception entry may change other PSTATE bits.
		if (memcmp(regs, expected, 32 * sizeof(uint64_t)) ||
		    ((regs[32] ^ expected[32]) & (UINT64_C(15) << 28)))
			goto invalid;
		if (full)
			full_frames++;
		else
			histogram[count]++;
		op = ldp ? replay_ldp(op, expected, file.entry_pc) : replay_sum(op, expected);
		continue;
invalid:
		fprintf(stderr, "Invalid record %" PRIu64 " (expected PC +0x%x)\n", i, 4 * op);
		return 1;
	}
	if (pos != size || op != code_len)
		return 1;
	printf("verified_records=%" PRIu64 "\nfull_frames=%" PRIu64 "\ndelta_histogram=", expected_records, full_frames);
	for (unsigned n = 0; n <= KTRACE_REG_COUNT; n++)
		printf("%s%" PRIu64, n ? "," : "", histogram[n]);
	putchar('\n');
	printf("trace_ring=%u ring_changes=%" PRIu64 "\n", (unsigned)first_cpu, cpu_changes);
	return 0;
}

int main(int argc, char **argv) {
	int ldp = argc == 4 && strcmp(argv[3], "--ldp") == 0;
	if (argc != 3 && !ldp) {
		fprintf(stderr, "Usage: %s trace.ktr iterations [--ldp]\n", argv[0]);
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
	int rc = verify(data, size, iterations, ldp);
	munmap((void *)data, size);
	return rc;
}
