#include "record.h"

#include <asm/ptrace.h>
#include <linux/string.h>

#include "kapi/kapi.h"
#include "ring.h"

static inline uint64_t input_word(const struct user_pt_regs *frame, uint32_t i) {
	if (i < 31u)
		return frame->regs[i];
	return i == 31u ? frame->sp : frame->pstate;
}

void record_emit(struct kt_reg_history *history, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	uint32_t insn, uint16_t flags, int force_full) {
	const struct user_pt_regs *cur = &regs->user_regs;
	uint64_t vals[KTRACE_REG_COUNT];
	uint64_t mask = 0;
	uint32_t count = 0;
	uint32_t i;
	uint64_t irq_flags;
	uint16_t cpu;
	struct ktrace_record_hdr hdr;
	int full;
	int push_rc;

	irq_flags = kapi_irq_save();
	cpu = kapi_cpu_id();

	full = force_full || !history->has_prev_regs ||
		(history->last_cpu != cpu) ||
		((step_count & (KT_FULL_FRAME_INTERVAL - 1u)) == 0);

	if (full) {
		for (i = 0; i < KTRACE_REG_COUNT; i++) {
			mask |= (1ULL << i);
			vals[count++] = input_word(cur, i);
		}
		flags |= KTRACE_REC_FULL_REGS;
	} else {
		for (i = 0; i < KTRACE_REG_COUNT; i++) {
			uint64_t value = input_word(cur, i);
			if (value != history->prev_regs[i]) {
				mask |= (1ULL << i);
				vals[count++] = value;
			}
		}
	}

	hdr.timestamp = kapi_timestamp();
	hdr.pc = regs->pc;
	hdr.reg_mask = mask;
	hdr.tid = tid;
	hdr.insn = insn;
	hdr.cpu = cpu;
	hdr.flags = flags;
	hdr.invocation_id = invocation_id;

	push_rc = ring_push_record(cpu, &hdr, vals, count);
	kapi_irq_restore(irq_flags);

	if (push_rc == 0) {
		memcpy(history->prev_regs, cur->regs, sizeof(cur->regs));
		history->prev_regs[31] = cur->sp;
		history->prev_regs[32] = cur->pstate;
		history->last_cpu = cpu;
		history->has_prev_regs = 1;
	} else {
		history->has_prev_regs = 0;
	}
}
