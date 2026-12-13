#include "record.h"

#include <asm/ptrace.h>
#include <linux/errno.h>

#include "kapi/kapi.h"
#include "ring.h"
#include "session.h"

static inline uint64_t input_word(const struct user_pt_regs *frame, uint32_t i) {
	if (i < 31u)
		return frame->regs[i];
	return i == 31u ? frame->sp : frame->pstate;
}

static int push_record_with_retry(const struct user_pt_regs *cur,
	struct ktrace_record_hdr *hdr, uint64_t *vals, uint32_t count,
	uint16_t cpu, uint64_t irq_flags) {
	uint64_t max_wait_ms = (irq_flags & KT_DAIF_IRQ_MASK) ?
		KT_RING_WAIT_IRQOFF_MS : KT_RING_WAIT_MAX_MS;
	uint32_t tries;

	for (tries = 0; tries < KT_RING_RETRY_LIMIT; tries++) {
		uint64_t f;
		uint16_t next_cpu;
		int rc;

		if (!ring_wait_space(cpu, KT_MAX_REC_BYTES, max_wait_ms, session_running))
			break;

		f = kapi_irq_save();
		next_cpu = kapi_cpu_id();
		if (next_cpu != cpu && !(hdr->flags & KTRACE_REC_FULL_REGS)) {
			uint32_t i;
			uint64_t mask = 0;
			count = 0;
			for (i = 0; i < KTRACE_REG_COUNT; i++) {
				mask |= (1ULL << i);
				vals[count++] = input_word(cur, i);
			}
			hdr->reg_mask = mask;
			hdr->flags |= KTRACE_REC_FULL_REGS;
		}
		cpu = next_cpu;
		hdr->cpu = cpu;
		hdr->timestamp = kapi_timestamp();
		rc = ring_try_push_irqoff(cpu, hdr, vals, count);
		kapi_irq_restore(f);

		if (rc != -ENOSPC)
			return rc;
	}

	{
		uint64_t f = kapi_irq_save();
		ring_account_drop_irqoff(cpu, hdr->flags);
		kapi_irq_restore(f);
	}
	return -ENOSPC;
}

int record_emit(struct kt_reg_history *history, uint32_t tid,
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
	int lossless = !(session_config()->cfg_flags & KTRACE_CFG_NO_LOSSLESS) &&
		kapi_can_sleep_bp();
	int high_water = 0;

	irq_flags = kapi_irq_save();
	cpu = kapi_cpu_id();

	full = force_full || !history->has_prev_regs ||
		(history->last_cpu != cpu) ||
		((step_count & (KT_FULL_FRAME_INTERVAL - 1u)) == 0);

	if (full) {
		for (i = 0; i < KTRACE_REG_COUNT; i++) {
			uint64_t value = input_word(cur, i);
			mask |= (1ULL << i);
			vals[count++] = value;
			history->prev_regs[i] = value;
		}
		flags |= KTRACE_REC_FULL_REGS;
	} else {
#pragma clang loop unroll(full)
		for (i = 0; i < KTRACE_REG_COUNT; i++) {
			uint64_t value = input_word(cur, i);
			if (value != history->prev_regs[i]) {
				mask |= (1ULL << i);
				vals[count++] = value;
				history->prev_regs[i] = value;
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

	push_rc = ring_try_push_irqoff(cpu, &hdr, vals, count);
	if (__builtin_expect(push_rc == 0 && lossless, 1))
		high_water = ring_above_high_water_irqoff(cpu);
	kapi_irq_restore(irq_flags);

	if (__builtin_expect(push_rc == -ENOSPC, 0)) {
		if (lossless) {
			history->last_cpu = cpu;
			history->has_prev_regs = 0;
			return -ENOSPC;
		}
		push_rc = push_record_with_retry(cur, &hdr, vals, count, cpu, irq_flags);
	}

	if (push_rc == 0) {
		history->last_cpu = hdr.cpu;
		history->has_prev_regs = 1;
		return high_water ? KT_REC_HIGH_WATER : KT_REC_OK;
	}
	history->has_prev_regs = 0;
	return push_rc;
}
