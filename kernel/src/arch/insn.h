#ifndef KTRACE_INSN_H
#define KTRACE_INSN_H

#include <ktypes.h>

#define KT_ATOMIC_SCAN_MAX 16u

static inline int arm64_is_load_exclusive(uint32_t insn) {
	return (insn & 0x3FC00000u) == 0x08400000u;
}

static inline int arm64_is_svc(uint32_t insn) {
	return (insn & 0xFFE0001Fu) == 0xD4000001u;
}

int arm64_scan_atomic_exits(uint64_t pc, uint64_t *exit_a, uint64_t *exit_b);

#endif
