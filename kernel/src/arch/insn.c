#include "insn.h"

#include <linux/errno.h>

#include "kapi/kapi.h"

static inline int is_store_exclusive(uint32_t insn) {
	return (insn & 0x3FC00000u) == 0x08000000u;
}

static int64_t sign_extend(uint64_t val, uint32_t bits) {
	uint64_t shift = 64u - bits;
	return (int64_t)(val << shift) >> shift;
}

static int decode_branch_target(uint64_t pc, uint32_t insn, uint64_t *target) {
	int64_t offset;

	if ((insn & 0xFF000010u) == 0x54000000u) {
		offset = sign_extend((insn >> 5) & 0x7ffffu, 19u) * 4;
		*target = pc + (uint64_t)offset;
		return 1;
	}
	if ((insn & 0x7E000000u) == 0x34000000u) {
		offset = sign_extend((insn >> 5) & 0x7ffffu, 19u) * 4;
		*target = pc + (uint64_t)offset;
		return 1;
	}
	if ((insn & 0x7E000000u) == 0x36000000u) {
		offset = sign_extend((insn >> 5) & 0x3fffu, 14u) * 4;
		*target = pc + (uint64_t)offset;
		return 1;
	}
	if ((insn & 0xFC000000u) == 0x14000000u) {
		offset = sign_extend(insn & 0x3ffffffu, 26u) * 4;
		*target = pc + (uint64_t)offset;
		return 1;
	}
	return 0;
}

int arm64_scan_atomic_exits(uint64_t ldxr_pc, uint64_t *exit_a, uint64_t *exit_b) {
	uint32_t insns[KT_ATOMIC_SCAN_MAX];
	uint32_t stxr_idx = 0;
	uint32_t i;

	*exit_a = 0;
	*exit_b = 0;

	for (i = 1; i < KT_ATOMIC_SCAN_MAX; i++) {
		uint32_t val = 0;
		if (kapi_read_user_u32_nofault(ldxr_pc + (uint64_t)i * 4u, &val) != 0)
			return -EFAULT;
		insns[i] = val;
		if (is_store_exclusive(val)) {
			stxr_idx = i;
			break;
		}
	}
	if (!stxr_idx)
		return -ENOENT;

	*exit_a = ldxr_pc + (uint64_t)(stxr_idx + 1u) * 4u;

	for (i = 1; i < stxr_idx; i++) {
		uint64_t target = 0;
		if (decode_branch_target(ldxr_pc + (uint64_t)i * 4u, insns[i], &target)) {
			if (target < ldxr_pc || target > ldxr_pc + (uint64_t)stxr_idx * 4u) {
				if (target != *exit_a) {
					*exit_b = target;
					break;
				}
			}
		}
	}
	return 0;
}
