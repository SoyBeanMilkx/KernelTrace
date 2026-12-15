#include "record.h"

#include <asm/current.h>
#include <asm/ptrace.h>
#include <linux/errno.h>
#include <linux/string.h>

#include "arch/fpsimd.h"
#include "arch/insn.h"
#include "kapi/kapi.h"
#include "ring.h"
#include "session.h"

static inline uint64_t input_word(const struct user_pt_regs *frame, uint32_t i) {
	if (i < 31u)
		return frame->regs[i];
	return i == 31u ? frame->sp : frame->pstate;
}

static uint32_t vec_bank_mask(const struct ktrace_vec128 *cur,
	const struct ktrace_vec128 *prev, int full) {
	uint32_t mask = 0;
	uint32_t i;

	if (full) {
		for (i = 0; i < KTRACE_VEC_BANK_REGS; i++) {
			if (cur[i].lo != 0)
				mask |= 1u << (i * 2u);
			if (cur[i].hi != 0)
				mask |= 1u << (i * 2u + 1u);
		}
		return mask;
	}
	for (i = 0; i < KTRACE_VEC_BANK_REGS; i++) {
		if (cur[i].lo != prev[i].lo)
			mask |= 1u << (i * 2u);
		if (cur[i].hi != prev[i].hi)
			mask |= 1u << (i * 2u + 1u);
	}
	return mask;
}

static __attribute__((noinline)) int push_vec_bank_irqoff(uint16_t cpu,
	uint64_t ts, uint64_t pc, uint32_t tid, uint32_t invocation_id,
	uint32_t valid_bits, const struct ktrace_vec128 *regs, uint32_t mask,
	int hi, int full) {
	struct ktrace_record_hdr hdr;
	uint64_t vals[KTRACE_VEC_BANK_WORDS];
	uint32_t count = 0;
	uint32_t m = mask;

	while (m) {
		uint32_t bit = (uint32_t)__builtin_ctz(m);
		uint32_t idx = bit >> 1;
		vals[count++] = (bit & 1u) ? regs[idx].hi : regs[idx].lo;
		m &= m - 1u;
	}

	hdr.timestamp = ts;
	hdr.pc = pc;
	hdr.reg_mask = (uint64_t)mask;
	hdr.tid = tid;
	hdr.insn = valid_bits;
	hdr.cpu = cpu;
	hdr.flags = (uint16_t)(KTRACE_REC_VEC_REGS |
		(hi ? KTRACE_REC_VEC_HI : 0u) |
		(full ? KTRACE_REC_FULL_REGS : 0u));
	hdr.invocation_id = invocation_id;
	return ring_try_push_irqoff(cpu, &hdr, vals, count);
}

static void fill_vec_emit(struct kt_vec_emit *ve,
	const struct kt_reg_history *history,
	const struct ktrace_vector_state *cur_vec, int full) {
	ve->valid_lo = 0;
	ve->valid_hi = 0;
	ve->lo_mask = 0;
	ve->hi_mask = 0;
	ve->emit_lo = 0;
	ve->emit_hi = 0;
	ve->vec_full = (uint8_t)(full || history->vec_state != KT_VEC_KNOWN);

	if (!ve->need_vec)
		return;
	if (ve->vec_ok) {
		ve->valid_lo = cur_vec->valid_mask & 0xffffu;
		ve->valid_hi = cur_vec->valid_mask >> 16;
		ve->lo_mask = vec_bank_mask(cur_vec->q, history->prev_vec.q, ve->vec_full);
		ve->hi_mask = vec_bank_mask(cur_vec->q + KTRACE_VEC_BANK_REGS,
			history->prev_vec.q + KTRACE_VEC_BANK_REGS, ve->vec_full);
		ve->emit_lo = (uint8_t)(ve->vec_full || ve->lo_mask != 0);
		ve->emit_hi = (uint8_t)(ve->vec_full || ve->hi_mask != 0);
	} else if (full || history->vec_state != KT_VEC_UNKNOWN) {
		ve->vec_full = 1;
		ve->emit_lo = 1;
		ve->emit_hi = 1;
	}
}

static uint32_t record_need_bytes(uint32_t gpr_count, const struct kt_vec_emit *ve) {
	uint32_t need = (uint32_t)sizeof(struct ktrace_record_hdr) +
		gpr_count * (uint32_t)sizeof(uint64_t);

	if (ve->emit_lo)
		need += (uint32_t)sizeof(struct ktrace_record_hdr) +
			(uint32_t)__builtin_popcount(ve->lo_mask) * (uint32_t)sizeof(uint64_t);
	if (ve->emit_hi)
		need += (uint32_t)sizeof(struct ktrace_record_hdr) +
			(uint32_t)__builtin_popcount(ve->hi_mask) * (uint32_t)sizeof(uint64_t);
	return need;
}

static int emit_gpr_and_vec_irqoff(uint16_t cpu,
	const struct ktrace_record_hdr *hdr, const uint64_t *vals, uint32_t count,
	const struct ktrace_vector_state *vec_src, const struct kt_vec_emit *ve) {
	int push_rc;

	if (!ve->emit_lo && !ve->emit_hi)
		return ring_try_push_irqoff(cpu, hdr, vals, count);

	push_rc = ring_check_space_irqoff(cpu, record_need_bytes(count, ve));
	if (push_rc != 0)
		return push_rc;

	push_rc = ring_try_push_irqoff(cpu, hdr, vals, count);
	if (push_rc == 0 && ve->emit_lo)
		push_vec_bank_irqoff(cpu, hdr->timestamp, hdr->pc, hdr->tid,
			hdr->invocation_id, ve->valid_lo, vec_src->q,
			ve->lo_mask, 0, ve->vec_full);
	if (push_rc == 0 && ve->emit_hi)
		push_vec_bank_irqoff(cpu, hdr->timestamp, hdr->pc, hdr->tid,
			hdr->invocation_id, ve->valid_hi,
			vec_src->q + KTRACE_VEC_BANK_REGS, ve->hi_mask, 1, ve->vec_full);
	return push_rc;
}

static int push_record_with_retry(const struct user_pt_regs *cur,
	const struct kt_reg_history *history, const struct ktrace_vector_state *cur_vec,
	struct kt_vec_emit *ve, uint32_t cfg_flags, struct ktrace_record_hdr *hdr,
	uint64_t *vals, uint32_t count, uint16_t cpu, uint64_t irq_flags) {
	const struct ktrace_vector_state *vec_src = cur_vec;
	uint64_t max_wait_ms = (irq_flags & KT_DAIF_IRQ_MASK) ?
		KT_RING_WAIT_IRQOFF_MS : KT_RING_WAIT_MAX_MS;
	uint32_t tries;

	for (tries = 0; tries < KT_RING_RETRY_LIMIT; tries++) {
		uint64_t f;
		uint16_t next_cpu;
		int rc;

		if (!ring_wait_space(cpu, KT_MAX_STEP_BYTES, max_wait_ms, session_running))
			break;

		f = kapi_irq_save();
		next_cpu = kapi_cpu_id();
		if (next_cpu != cpu) {
			if (!(hdr->flags & KTRACE_REC_FULL_REGS)) {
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
			if (!(cfg_flags & KTRACE_CFG_NO_VEC)) {
				if (!ve->need_vec) {
					ve->need_vec = 1;
					ve->vec_ok = (uint8_t)(history->vec_state == KT_VEC_KNOWN);
					vec_src = &history->prev_vec;
				}
				fill_vec_emit(ve, history, vec_src, 1);
			}
		}
		cpu = next_cpu;
		hdr->cpu = cpu;
		hdr->timestamp = kapi_timestamp();
		rc = emit_gpr_and_vec_irqoff(cpu, hdr, vals, count, vec_src, ve);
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
	uint32_t cfg_flags = session_config()->cfg_flags;
	uint64_t vals[KTRACE_REG_COUNT];
	struct ktrace_vector_state cur_vec;
	struct kt_vec_emit ve;
	uint64_t mask = 0;
	uint32_t count = 0;
	uint32_t i;
	uint64_t irq_flags;
	uint16_t cpu;
	struct ktrace_record_hdr hdr;
	int full;
	int vec_captured = 0;
	int push_rc;
	int lossless = !(cfg_flags & KTRACE_CFG_NO_LOSSLESS) && kapi_can_sleep_bp();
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

	ve.need_vec = (uint8_t)(!(cfg_flags & KTRACE_CFG_NO_VEC) &&
		(full || history->vec_state != KT_VEC_KNOWN ||
		 arm64_may_touch_vec(history->prev_insn)));
	ve.vec_ok = 0;
	if (ve.need_vec) {
		ve.vec_ok = (uint8_t)fpsimd_capture_current(current, &cur_vec);
		vec_captured = ve.vec_ok;
	}
	fill_vec_emit(&ve, history, &cur_vec, full);

	hdr.timestamp = kapi_timestamp();
	hdr.pc = regs->pc;
	hdr.reg_mask = mask;
	hdr.tid = tid;
	hdr.insn = insn;
	hdr.cpu = cpu;
	hdr.flags = flags;
	hdr.invocation_id = invocation_id;

	push_rc = emit_gpr_and_vec_irqoff(cpu, &hdr, vals, count, &cur_vec, &ve);
	if (__builtin_expect(push_rc == 0 && lossless, 1))
		high_water = ring_above_high_water_irqoff(cpu);
	kapi_irq_restore(irq_flags);

	if (__builtin_expect(push_rc == -ENOSPC, 0)) {
		if (lossless) {
			history->last_cpu = cpu;
			history->has_prev_regs = 0;
			history->vec_state = KT_VEC_UNINIT;
			return -ENOSPC;
		}
		push_rc = push_record_with_retry(cur, history, &cur_vec, &ve,
			cfg_flags, &hdr, vals, count, cpu, irq_flags);
	}

	if (push_rc == 0) {
		history->last_cpu = hdr.cpu;
		history->has_prev_regs = 1;
		history->prev_insn = insn;
		if (ve.need_vec) {
			if (ve.vec_ok) {
				if (vec_captured)
					memcpy(&history->prev_vec, &cur_vec, sizeof(cur_vec));
				history->vec_state = KT_VEC_KNOWN;
			} else {
				history->vec_state = KT_VEC_UNKNOWN;
				ring_account_vec_missing();
			}
		}
		return high_water ? KT_REC_HIGH_WATER : KT_REC_OK;
	}
	history->has_prev_regs = 0;
	history->vec_state = KT_VEC_UNINIT;
	return push_rc;
}
