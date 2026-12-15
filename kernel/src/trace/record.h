#ifndef KTRACE_RECORD_H
#define KTRACE_RECORD_H

#include <abi.h>

#define KT_FULL_FRAME_INTERVAL 1024u
#define KT_REC_OK 0
#define KT_REC_HIGH_WATER 1

struct pt_regs;

enum kt_vec_track_state {
	KT_VEC_UNINIT = 0,
	KT_VEC_KNOWN = 1,
	KT_VEC_UNKNOWN = 2,
};

struct kt_vec_emit {
	uint32_t valid_lo;
	uint32_t valid_hi;
	uint32_t lo_mask;
	uint32_t hi_mask;
	uint8_t emit_lo;
	uint8_t emit_hi;
	uint8_t vec_full;
	uint8_t need_vec;
	uint8_t vec_ok;
};

struct kt_reg_history {
	uint16_t last_cpu;
	uint16_t has_prev_regs;
	uint16_t vec_state;
	uint16_t reserved;
	uint32_t prev_insn;
	uint32_t pad;
	uint64_t prev_regs[KTRACE_REG_COUNT];
	struct ktrace_vector_state prev_vec;
};

int record_emit(struct kt_reg_history *history, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	uint32_t insn, uint16_t flags, int force_full);

#endif
