#ifndef KTRACE_RECORD_H
#define KTRACE_RECORD_H

#include <abi.h>

#define KT_FULL_FRAME_INTERVAL 1024u
#define KT_REC_OK 0
#define KT_REC_HIGH_WATER 1

struct pt_regs;

struct kt_reg_history {
	uint16_t last_cpu;
	uint16_t has_prev_regs;
	uint64_t prev_regs[KTRACE_REG_COUNT];
};

int record_emit(struct kt_reg_history *history, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	uint32_t insn, uint16_t flags, int force_full);

#endif
