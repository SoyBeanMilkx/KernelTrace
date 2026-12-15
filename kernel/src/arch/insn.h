#ifndef KTRACE_INSN_H
#define KTRACE_INSN_H

#include <ktypes.h>

#define KT_ATOMIC_SCAN_MAX 16u
#define KT_ARM64_UC_SP_OFF 0x1B0u
#define KT_ARM64_UC_PC_OFF 0x1B8u
#define KT_ARM64_VEC_OP0_MASK 0xC0C5u

static inline int arm64_is_load_exclusive(uint32_t insn) {
	return (insn & 0x3FC00000u) == 0x08400000u;
}

static inline int arm64_is_svc(uint32_t insn) {
	return (insn & 0xFFE0001Fu) == 0xD4000001u;
}

static inline int arm64_is_call(uint32_t insn) {
	if ((insn & 0xFC000000u) == 0x94000000u)
		return insn != 0x94000000u && insn != 0x94000001u;
	if ((insn & 0xFFFFFC1Fu) == 0xD63F0000u)
		return 1;
	if ((insn & 0xFFFFF81Fu) == 0xD63F081Fu)
		return 1;
	if ((insn & 0xFFFFF800u) == 0xD73F0800u)
		return 1;
	return 0;
}

static inline uint64_t arm64_indirect_call_target(uint32_t insn,
	const uint64_t regs[31]) {
	if ((insn & 0xFFFFFC1Fu) == 0xD63F0000u ||
	    (insn & 0xFFFFF81Fu) == 0xD63F081Fu ||
	    (insn & 0xFFFFF800u) == 0xD73F0800u) {
		uint32_t rn = (insn >> 5) & 0x1fu;
		return rn < 31u ? regs[rn] : 0ULL;
	}
	return 0ULL;
}

static inline int arm64_may_touch_vec(uint32_t insn) {
	return (int)((KT_ARM64_VEC_OP0_MASK >> ((insn >> 25) & 0xfu)) & 1u);
}

int arm64_scan_atomic_exits(uint64_t pc, uint64_t *exit_a, uint64_t *exit_b);

#endif
